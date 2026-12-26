//! A plain-language reading of a tool call for the approval card (TDS §7.5.1): what it does and
//! where the risk is. Pure and local: it reads the command, it never runs or sends it.
//!
//! The analysis is a guide for the user, not a security boundary. Every request still needs a
//! decision, and the exact input stays on the card.

use serde::Serialize;

use crate::domain::entities::RiskLevel;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Risk {
    pub level: RiskLevel,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalAnalysis {
    /// What the agent says the call is for (Claude Code's `description`), when it sent one.
    pub description: Option<String>,
    /// What the call will do, a few short lines.
    pub actions: Vec<String>,
    /// Where the risk is, highest first. Empty: nothing risky found (it may still write files
    /// inside the project; `actions` says what it does).
    pub risks: Vec<Risk>,
    /// The highest risk; `low` when it only reads.
    pub level: RiskLevel,
}

const MAX_ACTIONS: usize = 6;

fn rank(level: RiskLevel) -> u8 {
    match level {
        RiskLevel::Low => 0,
        RiskLevel::Medium => 1,
        RiskLevel::High => 2,
        RiskLevel::Critical => 3,
    }
}

#[derive(Default)]
struct Findings {
    runs: Vec<String>,
    actions: Vec<String>,
    risks: Vec<Risk>,
    /// Files this call creates itself; deleting them again is cleanup, not a risk.
    written: Vec<String>,
    /// Shell functions the command defines; calling them runs nothing new.
    functions: Vec<String>,
    /// Variables this command sets from `mktemp`; paths under them are temporary.
    temp_vars: Vec<String>,
    /// The command waits for its background jobs (`wait`), so none outlives it.
    waited: bool,
}

impl Findings {
    fn action(&mut self, text: impl Into<String>) {
        let text = text.into();
        if !self.actions.contains(&text) {
            self.actions.push(text);
        }
    }
    fn run(&mut self, label: impl Into<String>) {
        let label = label.into();
        if !self.runs.contains(&label) {
            self.runs.push(label);
        }
    }
    fn risk(&mut self, level: RiskLevel, text: impl Into<String>) {
        let text = text.into();
        if !self.risks.iter().any(|r| r.text == text) {
            self.risks.push(Risk { level, text });
        }
    }
}

/// Reads one tool call. `working_directory` is the session's folder, used to tell writes inside
/// the project from writes elsewhere.
pub fn analyze(
    tool_name: &str,
    input: &serde_json::Value,
    working_directory: Option<&str>,
) -> ApprovalAnalysis {
    let description = input
        .get("description")
        .and_then(|d| d.as_str())
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(str::to_owned);
    let text = |key: &str| input.get(key).and_then(|v| v.as_str()).unwrap_or("");
    let mut f = Findings::default();
    let cwd = working_directory.unwrap_or("");
    match tool_name {
        "Bash" => bash(text("command"), cwd, &mut f),
        "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => {
            let path = [text("file_path"), text("notebook_path"), text("path")]
                .into_iter()
                .find(|p| !p.is_empty())
                .unwrap_or("a file");
            let verb = if tool_name == "Write" {
                "Writes"
            } else {
                "Edits"
            };
            f.action(format!("{verb} {}", show_path(path, cwd)));
            write_risk(path, cwd, &mut f);
        }
        "WebFetch" | "WebSearch" => {
            let what = [text("url"), text("query")]
                .into_iter()
                .find(|p| !p.is_empty())
                .unwrap_or("the web");
            f.action(format!("Reads from the web: {what}"));
            f.risk(RiskLevel::Medium, "Uses the network");
        }
        _ => f.action(format!("Uses the {tool_name} tool")),
    }
    if !f.runs.is_empty() {
        let mut runs = f
            .runs
            .iter()
            .take(8)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        if f.runs.len() > 8 {
            runs.push_str(&format!(" and {} more", f.runs.len() - 8));
        }
        f.actions.insert(0, format!("Runs {runs}"));
    }
    f.actions = summarize_actions(std::mem::take(&mut f.actions));
    f.risks.sort_by_key(|r| std::cmp::Reverse(rank(r.level)));
    let level = f
        .risks
        .iter()
        .map(|r| r.level)
        .max_by_key(|l| rank(*l))
        .unwrap_or(RiskLevel::Low);
    ApprovalAnalysis {
        description,
        actions: f.actions,
        risks: f.risks,
        level,
    }
}

// ---------------------------------------------------------------------------------------------
// Bash

/// One simple command and how it is connected to the ones around it.
pub(crate) struct Segment {
    pub(crate) words: Vec<String>,
    /// Its input comes from a pipe.
    pub(crate) piped_in: bool,
    /// The command whose output it reads, when piped.
    pub(crate) piped_from: Option<String>,
    /// Ends with a single `&`.
    pub(crate) background: bool,
    /// The body of a here-document it reads, if any.
    pub(crate) heredoc: Option<String>,
    /// The segment as written (quotes kept, runs of spaces collapsed), followed by its
    /// here-document body when it has one. Exact allow rules compare against this.
    pub(crate) raw: String,
}

/// The commands inside `$(…)` and backticks, outermost first.
fn substitutions(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '$' && chars.get(i + 1) == Some(&'(') {
            let start = i + 2;
            let mut depth = 1;
            let mut j = start;
            while j < chars.len() && depth > 0 {
                match chars[j] {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    _ => {}
                }
                j += 1;
            }
            let end = if depth == 0 { j - 1 } else { chars.len() };
            out.push(chars[start..end].iter().collect());
            i = j;
        } else if chars[i] == '`' {
            let start = i + 1;
            let end = chars[start..]
                .iter()
                .position(|c| *c == '`')
                .map_or(chars.len(), |p| start + p);
            out.push(chars[start..end].iter().collect());
            i = end + 1;
        } else {
            i += 1;
        }
    }
    out
}

/// Programs whose output a substitution may take without hiding anything: they only read, or
/// make a temporary folder (`$(mktemp -d)`, `$(git rev-parse --show-toplevel)`).
const SUBSTITUTION_SAFE: &[&str] = &[
    "mktemp", "pwd", "date", "basename", "dirname", "realpath", "readlink", "uname", "whoami",
    "nproc", "which", "cat", "head", "tail", "ls", "wc", "echo", "printf", "grep", "sort", "uniq",
    "tr", "cut", "id", "hostname",
];

/// Whether one substituted command only reads: every part is a known read-only program, with
/// no redirection, no further substitution and nothing that runs other code.
fn transparent(inner: &str) -> bool {
    if inner.contains("$(") || inner.contains('`') || inner.contains("<(") || inner.contains('>') {
        return false;
    }
    let segs = segments(inner);
    !segs.is_empty()
        && segs.iter().all(|seg| {
            let words = command_words(&seg.words);
            let Some(first) = words.first() else {
                return false;
            };
            let prog = base(first);
            let args: Vec<&str> = words[1..].iter().map(String::as_str).collect();
            match prog {
                "git" => {
                    matches!(
                        git_subcommand(&args).map(|(_, sub)| sub),
                        Some("rev-parse" | "ls-files" | "status" | "log" | "describe")
                    ) || (args.contains(&"branch") && args.contains(&"--show-current"))
                        || (args.contains(&"diff") && args.contains(&"--name-only"))
                }
                "sysctl" => args.contains(&"-n") && !args.iter().any(|a| a.contains('=')),
                "node" | "npm" | "npx" | "python3" | "python" => {
                    args.len() == 1 && matches!(args[0], "-v" | "--version")
                }
                _ => SUBSTITUTION_SAFE.contains(&prog),
            }
        })
}

/// Why substitutions in `text` hide what runs, if they do. A substitution of a read-only
/// command (`$(mktemp -d)`, `$(git rev-parse --show-toplevel)`) hides nothing.
pub(crate) fn hidden_substitution(text: &str) -> Option<&'static str> {
    if text.contains("<(") || text.contains(">(") {
        return Some("a process substitution");
    }
    let backtick = text.contains('`');
    substitutions(text)
        .iter()
        .find(|inner| !transparent(inner))
        .map(|_| {
            if backtick {
                "a backtick command substitution"
            } else {
                "a command substitution $(…)"
            }
        })
}

/// Collapses runs of whitespace to one space and trims.
pub(crate) fn squash(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn bash(command: &str, cwd: &str, f: &mut Findings) {
    let all = segments(command);
    // `a & b & wait` waits for its jobs: nothing is left running in the background.
    f.waited = all
        .iter()
        .any(|seg| command_words(&seg.words).first().map(|w| base(w)) == Some("wait"))
        && !all.iter().any(|seg| {
            command_words(&seg.words)
                .iter()
                .any(|w| matches!(base(w), "nohup" | "disown" | "setsid"))
        });
    for seg in &all {
        for w in &seg.words {
            let w = w.strip_prefix("export ").unwrap_or(w);
            if let Some((name, value)) = w.split_once('=')
                && is_assignment(w)
                && value.contains("mktemp")
            {
                f.temp_vars.push(name.to_owned());
            }
        }
    }
    for seg in all {
        simple_command(&seg, cwd, f);
    }
}

/// Splits a script into simple commands. Here-document bodies are kept apart from the commands,
/// so their text is never read as commands.
pub(crate) fn segments(command: &str) -> Vec<Segment> {
    let mut out = Vec::new();
    let mut lines = command.lines().peekable();
    let mut logical = String::new();
    while let Some(line) = lines.next() {
        // Line continuations.
        if let Some(stripped) = line.strip_suffix('\\') {
            logical.push_str(stripped);
            logical.push(' ');
            continue;
        }
        logical.push_str(line);
        // A quoted string that spans lines belongs to one command.
        if has_open_quote(&logical) && lines.peek().is_some() {
            logical.push('\n');
            continue;
        }
        let full = std::mem::take(&mut logical);
        let delimiter = heredoc_delimiter(&full);
        let mut body = None;
        if let Some(delim) = delimiter {
            let mut text = String::new();
            for next in lines.by_ref() {
                if next.trim() == delim {
                    break;
                }
                text.push_str(next);
                text.push('\n');
            }
            body = Some(text);
        }
        let mut line_segments = split_line(&full);
        // The here-document belongs to the command that names it.
        if let Some(body) = body
            && let Some(seg) = line_segments
                .iter_mut()
                .find(|s| s.words.iter().any(|w| w.starts_with("<<")))
        {
            seg.raw = squash(&format!("{}\n{}", seg.raw, body));
            seg.heredoc = Some(body);
        }
        out.extend(line_segments);
    }
    out
}

fn has_open_quote(text: &str) -> bool {
    if text.contains("<<") {
        return false;
    }
    let mut quote: Option<char> = None;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') | (None, '\\') => {
                chars.next();
            }
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            (None, '#') => break,
            _ => {}
        }
    }
    quote.is_some()
}

/// `cat > x <<'EOF'` → `EOF`.
fn heredoc_delimiter(line: &str) -> Option<String> {
    let at = line.find("<<")?;
    let rest = line[at + 2..].trim_start_matches(['-', '~']).trim_start();
    if rest.starts_with('<') {
        return None; // `<<<` is a here-string
    }
    let word: String = rest
        .chars()
        .take_while(|c| !c.is_whitespace() && *c != ';' && *c != '|' && *c != '&' && *c != ')')
        .collect();
    let word = word.trim_matches(['\'', '"']).to_owned();
    (!word.is_empty()).then_some(word)
}

/// Splits one line on `;`, `&&`, `||`, `|` and `&`, honouring quotes, into words.
fn split_line(line: &str) -> Vec<Segment> {
    let mut out: Vec<Segment> = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut quote: Option<char> = None;
    let mut piped_in = false;
    let mut chars = line.char_indices().peekable();
    // Where the current segment starts in `line`.
    let mut start = 0usize;
    let flush_word = |word: &mut String, words: &mut Vec<String>| {
        if !word.is_empty() {
            words.push(std::mem::take(word));
        }
    };
    let mut close = |words: &mut Vec<String>, piped_in: bool, background: bool, raw: &str| {
        if !words.is_empty() {
            let piped_from = if piped_in {
                out.last().and_then(|s: &Segment| program(&s.words))
            } else {
                None
            };
            out.push(Segment {
                words: std::mem::take(words),
                piped_in,
                piped_from,
                background,
                heredoc: None,
                raw: squash(raw),
            });
        }
    };
    let mut end = line.len();
    while let Some((at, c)) = chars.next() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            } else if c == '\\' && q == '"' {
                if let Some((_, n)) = chars.next() {
                    word.push(n);
                }
            } else {
                word.push(c);
            }
            continue;
        }
        match c {
            '\'' | '"' => quote = Some(c),
            // `$(...)` and `<(...)` stay inside one word.
            '(' if word.ends_with('$') || word.ends_with('<') || word.ends_with('>') => {
                word.push(c);
                let mut depth = 1;
                for (_, n) in chars.by_ref() {
                    word.push(n);
                    match n {
                        '(' => depth += 1,
                        ')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
            }
            '\\' => {
                if let Some((_, n)) = chars.next() {
                    word.push(n);
                }
            }
            '#' if word.is_empty() => {
                // a comment
                end = at;
                break;
            }
            ' ' | '\t' => flush_word(&mut word, &mut words),
            ';' => {
                flush_word(&mut word, &mut words);
                close(&mut words, piped_in, false, &line[start..at]);
                start = at + 1;
                piped_in = false;
            }
            '|' => {
                flush_word(&mut word, &mut words);
                if chars.peek().map(|(_, n)| *n) == Some('|') {
                    chars.next();
                    close(&mut words, piped_in, false, &line[start..at]);
                    start = at + 2;
                    piped_in = false;
                } else {
                    close(&mut words, piped_in, false, &line[start..at]);
                    start = at + 1;
                    piped_in = true;
                }
            }
            '&' => {
                // `2>&1` and `&>` are redirections, not separators.
                if word.ends_with('>') || chars.peek().map(|(_, n)| *n) == Some('>') {
                    word.push(c);
                    continue;
                }
                flush_word(&mut word, &mut words);
                if chars.peek().map(|(_, n)| *n) == Some('&') {
                    chars.next();
                    close(&mut words, piped_in, false, &line[start..at]);
                    start = at + 2;
                } else {
                    close(&mut words, piped_in, true, &line[start..at]);
                    start = at + 1;
                }
                piped_in = false;
            }
            _ => word.push(c),
        }
    }
    flush_word(&mut word, &mut words);
    close(&mut words, piped_in, false, &line[start.min(end)..end]);
    out
}

/// The program a segment runs: its first word after variable assignments and `export`.
fn program(words: &[String]) -> Option<String> {
    command_words(words).first().map(|w| base(w).to_owned())
}

pub(crate) fn base(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

const LEADING_KEYWORDS: &[&str] = &["do", "then", "else", "elif", "if", "while", "until", "!"];
const CLOSING: &[&str] = &["done", "fi", "esac", ";;"];

/// The words after assignments and leading shell keywords, with redirections taken out.
pub(crate) fn command_words(words: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut skip_next = false;
    for (i, raw) in words.iter().enumerate() {
        // `(` / `{` grouping around commands.
        let trimmed = if out.is_empty() {
            raw.trim_start_matches(['(', '{', '!'])
        } else {
            raw.as_str()
        };
        let trimmed = trimmed.trim_end_matches([')', '}']);
        if trimmed.is_empty() {
            continue;
        }
        let w = &trimmed.to_owned();
        if skip_next {
            skip_next = false;
            continue;
        }
        if out.is_empty() && (is_assignment(w) || (i == 0 && (w == "env" || w == "time"))) {
            continue;
        }
        // Shell keywords before the command (`do rm x`, `if grep …`, `then if …`) and the
        // words that only close a block (`done`, `fi`) are not the program that runs.
        if out.is_empty()
            && (LEADING_KEYWORDS.contains(&w.as_str()) || CLOSING.contains(&w.as_str()))
        {
            continue;
        }
        if let Some((_, target)) = redirection(w) {
            if target.is_empty() {
                skip_next = true;
            }
            continue;
        }
        // `2>&1`, `>&2`: duplications, not arguments.
        let bare = w.trim_start_matches(|c: char| c.is_ascii_digit() || c == '&');
        if bare.starts_with(">&") || bare.starts_with("<&") {
            continue;
        }
        if w.starts_with("<<") || w == "<" {
            skip_next = w == "<" || w == "<<";
            continue;
        }
        out.push(w.clone());
    }
    out
}

/// `>file`, `>>file`, `2>file`, `&>file`: (append, target). `2>&1` is not a write.
fn redirection(word: &str) -> Option<(bool, String)> {
    let rest = word.trim_start_matches(|c: char| c.is_ascii_digit() || c == '&');
    let rest = rest.strip_prefix('>')?;
    let (append, target) = match rest.strip_prefix('>') {
        Some(t) => (true, t),
        None => (false, rest),
    };
    if target.starts_with('&') {
        return None;
    }
    Some((append, target.to_owned()))
}

/// Files a segment writes with `>` / `>>`.
fn redirect_targets(words: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut iter = words.iter().peekable();
    while let Some(w) = iter.next() {
        if let Some((_, target)) = redirection(w) {
            let target = if target.is_empty() {
                iter.next().cloned().unwrap_or_default()
            } else {
                target
            };
            if !target.is_empty() && target != "/dev/null" && !target.starts_with("/dev/") {
                out.push(target);
            }
        }
    }
    out
}

fn show_path(path: &str, cwd: &str) -> String {
    if !cwd.is_empty()
        && let Some(rest) = path.strip_prefix(cwd)
        && let Some(rest) = rest.strip_prefix('/')
    {
        return rest.to_owned();
    }
    path.to_owned()
}

/// Temporary locations, and paths held in a variable (`$T`, `$(mktemp -d)`), which are almost
/// always scratch folders.
fn is_temporary(path: &str) -> bool {
    if path.starts_with('$') {
        return true;
    }
    // Inside a temporary folder, folder by folder (`/tmp/x`, never `/tmpfoo`), and never by
    // climbing out of it (`/tmp/../Users/me`).
    !path.split('/').any(|part| part == "..")
        && TEMP_ROOTS
            .iter()
            .any(|root| path == *root || path.starts_with(&format!("{root}/")))
}

const TEMP_ROOTS: &[&str] = &[
    "/tmp",
    "/private/tmp",
    "/var/folders",
    "/private/var/folders",
];

/// A temporary folder itself, or everything in it at once (`/tmp`, `/tmp/`, `/tmp/*`): other
/// apps' temporary files go too.
fn wipes_temp_root(path: &str) -> bool {
    let p = path.trim_end_matches('*').trim_end_matches('/');
    TEMP_ROOTS.contains(&p)
}

/// A path to delete that is temporary: under `/tmp` and the like, or under a variable this
/// same command set from `mktemp` (`T=$(mktemp -d); rm -rf $T`). Any other variable, such as
/// a loop's `$f`, could be anything.
fn temporary_target(path: &str, temp_vars: &[String]) -> bool {
    match path.strip_prefix('$') {
        Some(rest) => {
            let name: String = rest
                .trim_start_matches('{')
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            name == "TMPDIR" || temp_vars.contains(&name)
        }
        None => is_temporary(path),
    }
}

/// Writing outside the session's folder (other than temporary files) is high risk. Relative
/// paths count as inside: a `cd` earlier in the command can move anywhere in the project.
fn write_risk(path: &str, cwd: &str, f: &mut Findings) {
    let absolute = path.starts_with('/') || path.starts_with('~');
    if !absolute || path.contains('$') {
        return;
    }
    let temporary = is_temporary(path);
    let inside = !cwd.is_empty() && (path == cwd || path.starts_with(&format!("{cwd}/")));
    if !temporary && !inside {
        f.risk(
            RiskLevel::High,
            format!("Writes outside the project: {path}"),
        );
    }
}

pub(crate) const READ_ONLY: &[&str] = &[
    "cat", "head", "tail", "less", "grep", "egrep", "rg", "ls", "wc", "echo", "printf", "pwd",
    "which", "type", "test", "[", "true", "false", "diff", "sort", "uniq", "cut", "tr", "jq",
    "stat", "file", "tree", "du", "df", "date", "sleep", "wait", "basename", "dirname", "realpath",
    "readlink", "env", "printenv", "column", "nl", "md5", "shasum", "cmp", "comm", "cd", "pushd",
    "popd", "set", "export", "unset", "source", ".", "for", "case", "exit", "return", "local",
    "read", "mktemp", "xxd", "od", "strings", "awk", "lsof", "ps", "pgrep", "whoami", "uname",
    "id", "hostname", "sed", "break", "continue", "trap", "shift", "seq", "tee",
];

fn simple_command(seg: &Segment, cwd: &str, f: &mut Findings) {
    let mut words = command_words(&seg.words);
    // `name(){ body`: a function definition; read its body as a command.
    if let Some((name, rest)) = words.first().and_then(|w| w.split_once("()")) {
        if !name.is_empty() {
            f.functions.push(name.to_owned());
        }
        let rest = rest.trim_start_matches(['{', ' ']).to_owned();
        words.remove(0);
        if !rest.is_empty() {
            words.insert(0, rest);
        }
        words = command_words(&words);
    }
    let Some(first) = words.first() else {
        // Assignments only (`A=$!`): nothing runs.
        return;
    };
    if f.functions.iter().any(|name| name == first) {
        return;
    }
    // `node -v`, `npm --version`: only prints a version.
    if words.len() == 2 && ["-v", "-V", "--version"].contains(&words[1].as_str()) {
        return;
    }
    let prog = base(first).to_owned();
    let args: Vec<&str> = words[1..].iter().map(String::as_str).collect();
    for target in redirect_targets(&seg.words) {
        // Output captured into a variable's folder (logs in `$O/`) is not worth a line.
        if !target.starts_with('$') && !target.ends_with(".log") {
            f.action(format!("Writes {}", show_path(&target, cwd)));
        }
        write_risk(&target, cwd, f);
        f.written.push(target);
    }
    if seg.background && !f.waited {
        f.risk(RiskLevel::Medium, "Starts processes in the background");
    }
    match prog.as_str() {
        "sudo" | "doas" => {
            f.risk(RiskLevel::High, "Runs a command as administrator (sudo)");
            let rest = Segment {
                words: words[1..].to_vec(),
                piped_in: seg.piped_in,
                piped_from: seg.piped_from.clone(),
                background: false,
                heredoc: seg.heredoc.clone(),
                raw: seg.raw.clone(),
            };
            simple_command(&rest, cwd, f);
        }
        "xargs" => {
            // xargs runs the command after its options on the input it reads.
            let at = args
                .iter()
                .position(|a| !a.starts_with('-'))
                .unwrap_or(args.len());
            let rest: Vec<String> = args[at..].iter().map(|s| (*s).to_owned()).collect();
            if !rest.is_empty() {
                let from = seg
                    .piped_from
                    .clone()
                    .map(|p| format!(" (files from {p})"))
                    .unwrap_or_default();
                let inner = Segment {
                    words: rest,
                    piped_in: false,
                    piped_from: None,
                    background: false,
                    heredoc: None,
                    raw: String::new(),
                };
                let before = f.actions.len();
                simple_command(&inner, cwd, f);
                if !from.is_empty() {
                    for a in f.actions.iter_mut().skip(before) {
                        a.push_str(&from);
                    }
                }
                f.risk(
                    RiskLevel::Medium,
                    "Applies a command to many files at once (xargs)",
                );
            }
        }
        "rm" | "rmdir" | "unlink" | "shred" => {
            let recursive = args
                .iter()
                .any(|a| a.starts_with('-') && !a.starts_with("--") && a.contains('r'))
                || args.contains(&"--recursive");
            let targets: Vec<&str> = args
                .iter()
                .copied()
                .filter(|a| !a.starts_with('-'))
                .collect();
            // Temporary files, and files this same call created, are cleanup.
            let wipes: Vec<&str> = targets
                .iter()
                .copied()
                .filter(|t| wipes_temp_root(t))
                .collect();
            for root in &wipes {
                f.action(format!("Deletes {root}"));
                f.risk(
                    RiskLevel::High,
                    format!("Deletes all temporary files on this Mac ({root})"),
                );
            }
            let targets: Vec<&str> = targets
                .into_iter()
                .filter(|t| !wipes_temp_root(t))
                .collect();
            let (cleanup, real): (Vec<&str>, Vec<&str>) = targets.iter().partition(|t| {
                temporary_target(t, &f.temp_vars)
                    || f.written
                        .iter()
                        .any(|w| w == *t || show_path(w, cwd) == **t)
            });
            if !cleanup.is_empty() {
                f.action(format!("Cleans up {}", shorten(&cleanup, cwd)));
            }
            if !real.is_empty() {
                let list = shorten(&real, cwd);
                f.action(format!("Deletes {list}"));
                f.risk(
                    RiskLevel::High,
                    if recursive {
                        format!("Deletes files and folders recursively: {list}")
                    } else {
                        format!("Deletes files: {list}")
                    },
                );
            }
        }
        "git" => git(&args, cwd, f),
        "chmod" | "chown" | "chgrp" => {
            f.action(format!("Changes permissions ({prog})"));
            f.risk(
                RiskLevel::High,
                format!("Changes file permissions or ownership ({prog})"),
            );
        }
        "curl" | "wget" => {
            let url = args
                .iter()
                .find(|a| a.contains("://"))
                .copied()
                .unwrap_or("a URL");
            f.action(format!("Downloads {url}"));
            f.risk(RiskLevel::Medium, "Uses the network");
        }
        "sh" | "bash" | "zsh" | "fish" => {
            if matches!(seg.piped_from.as_deref(), Some("curl" | "wget")) {
                f.risk(RiskLevel::High, "Runs a script downloaded from the network");
            } else if let Some(i) = args.iter().position(|a| *a == "-c")
                && let Some(script) = args.get(i + 1)
            {
                bash(script, cwd, f);
            } else if let Some(script) = args.iter().find(|a| !a.starts_with('-')) {
                f.run(format!("{prog} {script}"));
            } else {
                f.risk(RiskLevel::Medium, "Runs an inline script");
            }
        }
        "python" | "python3" | "node" | "ruby" | "perl" | "deno" | "bun"
            if is_inline(&args, seg) =>
        {
            let script = seg.heredoc.clone().or_else(|| {
                args.iter()
                    .position(|a| *a == "-c" || *a == "-e")
                    .and_then(|i| args.get(i + 1).map(|s| (*s).to_owned()))
            });
            let edited = script.as_deref().map(script_writes).unwrap_or_default();
            if edited.is_empty() {
                f.action(format!("Runs an inline {prog} script"));
            } else {
                f.action(format!(
                    "Edits {} ({prog} script)",
                    shorten(&edited.iter().map(String::as_str).collect::<Vec<_>>(), cwd)
                ));
                // Paths read out of a script are a guess, so they name files but raise no
                // risk of their own; the inline-script risk below already asks for a look.
            }
            f.risk(
                RiskLevel::Medium,
                "Runs an inline script; read it to see what it changes",
            );
        }
        "sed" | "perl"
            if args
                .iter()
                .any(|a| a.starts_with("-i") || *a == "--in-place") =>
        {
            let files: Vec<&str> = args
                .iter()
                .copied()
                .filter(|a| !a.starts_with('-') && (a.contains('/') || a.contains('.')))
                .filter(|a| !a.starts_with("s/") && !a.starts_with("s|"))
                .collect();
            if files.is_empty() {
                f.action("Replaces text in files (sed -i)");
            } else {
                f.action(format!(
                    "Replaces text in {} (sed -i)",
                    shorten(&files, cwd)
                ));
            }
            f.risk(RiskLevel::Medium, "Changes files in place");
        }
        "npm" | "pnpm" | "yarn" | "bun" => package_manager(&prog, &args, f),
        "npx" | "pnpx" | "bunx" => {
            let tool: Vec<&str> = args
                .iter()
                .copied()
                .filter(|a| !a.starts_with('-') && !a.starts_with('$'))
                .take(2)
                .collect();
            f.run(format!("{prog} {}", tool.join(" ")).trim_end().to_owned());
        }
        "pip" | "pip3" | "brew" | "cargo" | "go" | "gem"
            if args
                .first()
                .is_some_and(|a| ["install", "add", "get"].contains(a)) =>
        {
            f.action(format!("Installs packages ({prog} {})", args[0]));
            f.risk(RiskLevel::Medium, "Installs packages from the network");
        }
        "mv" | "cp" | "rsync" | "ln" => {
            let targets: Vec<&str> = args
                .iter()
                .copied()
                .filter(|a| !a.starts_with('-'))
                .collect();
            let verb = match prog.as_str() {
                "mv" => "Moves",
                "ln" => "Links",
                _ => "Copies",
            };
            f.action(format!("{verb} {}", shorten(&targets, cwd)));
            if let Some(dest) = targets.last() {
                write_risk(dest, cwd, f);
                f.written.push((*dest).to_owned());
            }
        }
        "mkdir" | "touch" => {
            let targets: Vec<&str> = args
                .iter()
                .copied()
                .filter(|a| !a.starts_with('-'))
                .collect();
            let verb = if prog == "mkdir" {
                "Creates folders"
            } else {
                "Creates files"
            };
            f.action(format!("{verb} {}", shorten(&targets, cwd)));
            for t in targets {
                write_risk(t, cwd, f);
                f.written.push(t.to_owned());
            }
        }
        "kill" | "pkill" | "killall" => {
            f.action(format!("Stops processes ({prog})"));
            f.risk(RiskLevel::Medium, "Stops running processes");
        }
        "find" if args.iter().any(|a| *a == "-delete" || *a == "-exec") => {
            if args.contains(&"-delete") || args.windows(2).any(|w| w[0] == "-exec" && w[1] == "rm")
            {
                f.action("Deletes the files find matches");
                f.risk(RiskLevel::High, "Deletes files (find)");
            } else {
                f.action("Runs a command on the files find matches");
                f.risk(
                    RiskLevel::Medium,
                    "Applies a command to many files at once (find -exec)",
                );
            }
        }
        "dd" | "mkfs" | "diskutil" => {
            f.action(format!("Runs {prog}"));
            f.risk(RiskLevel::Critical, format!("Writes to disks ({prog})"));
        }
        "cat" if seg.heredoc.is_some() => {} // `cat > file <<EOF`: the write is the redirection
        p if READ_ONLY.contains(&p) => {}
        _ => {
            let sub = args
                .first()
                .filter(|a| !a.starts_with('-'))
                .map(|a| format!(" {a}"));
            f.run(format!("{prog}{}", sub.unwrap_or_default()));
        }
    }
}

fn is_inline(args: &[&str], seg: &Segment) -> bool {
    seg.heredoc.is_some()
        || seg.piped_in
        || args.first() == Some(&"-")
        || args.iter().any(|a| *a == "-c" || *a == "-e")
}

/// Files an inline script opens for writing: `open('a.txt', 'w')`, or `p='a.txt'` then
/// `open(p, 'w')`, or `writeFileSync('a.txt'`.
fn script_writes(script: &str) -> Vec<String> {
    let writes = script.contains(".write(")
        || script.contains("'w')")
        || script.contains("\"w\")")
        || script.contains("writeFile")
        || script.contains("write_text");
    if !writes {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    for literal in quoted(script) {
        let looks_like_path = !literal.contains([' ', '\n', '\\', '(', '?', '[', '{', '*', '$'])
            && literal.len() < 200
            && literal.rsplit('/').next().is_some_and(|name| {
                name.rsplit_once('.').is_some_and(|(stem, ext)| {
                    stem.chars().any(|c| c.is_ascii_alphabetic())
                        && (1..=5).contains(&ext.len())
                        && ext.chars().all(|c| c.is_ascii_alphanumeric())
                        && ext.chars().any(|c| c.is_ascii_alphabetic())
                })
            });
        if looks_like_path && !out.contains(&literal) {
            out.push(literal);
        }
    }
    out
}

/// Single- and double-quoted literals in a script (not triple-quoted blocks).
fn quoted(script: &str) -> Vec<String> {
    let mut out = Vec::new();
    let chars: Vec<char> = script.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' || c == '"' {
            if chars.get(i + 1) == Some(&c) && chars.get(i + 2) == Some(&c) {
                // Skip a triple-quoted block.
                let mut j = i + 3;
                while j + 2 < chars.len()
                    && !(chars[j] == c && chars[j + 1] == c && chars[j + 2] == c)
                {
                    j += 1;
                }
                i = j + 3;
                continue;
            }
            let mut j = i + 1;
            let mut s = String::new();
            while j < chars.len() && chars[j] != c && chars[j] != '\n' {
                s.push(chars[j]);
                j += 1;
            }
            if j < chars.len() && chars[j] == c {
                out.push(s);
            }
            i = j + 1;
        } else {
            i += 1;
        }
    }
    out
}

/// Folds three or more plain writes into one line, then caps the list with an explicit
/// "and N more actions" so nothing is dropped silently.
fn summarize_actions(actions: Vec<String>) -> Vec<String> {
    let writes: Vec<&str> = actions
        .iter()
        .filter_map(|a| a.strip_prefix("Writes "))
        .collect();
    let mut out: Vec<String> = if writes.len() >= 3 {
        let shown = writes
            .iter()
            .take(3)
            .copied()
            .collect::<Vec<_>>()
            .join(", ");
        let line = if writes.len() > 3 {
            format!(
                "Writes {} files: {shown} and {} more",
                writes.len(),
                writes.len() - 3
            )
        } else {
            format!("Writes {} files: {shown}", writes.len())
        };
        let mut placed = false;
        let mut v = Vec::new();
        for a in &actions {
            if a.starts_with("Writes ") {
                if !placed {
                    v.push(line.clone());
                    placed = true;
                }
            } else {
                v.push(a.clone());
            }
        }
        v
    } else {
        actions
    };
    if out.len() > MAX_ACTIONS {
        let hidden = out.len() - (MAX_ACTIONS - 1);
        out.truncate(MAX_ACTIONS - 1);
        out.push(format!("and {hidden} more actions"));
    }
    out
}

/// `a, b and 3 more`.
fn shorten(items: &[&str], cwd: &str) -> String {
    if items.is_empty() {
        return "files".into();
    }
    let shown: Vec<String> = items.iter().take(3).map(|p| show_path(p, cwd)).collect();
    if items.len() > 3 {
        format!("{} and {} more", shown.join(", "), items.len() - 3)
    } else {
        shown.join(", ")
    }
}

/// Git options that come before the subcommand and take the next word as their value.
const GIT_GLOBAL_WITH_VALUE: &[&str] = &[
    "-C",
    "-c",
    "--git-dir",
    "--work-tree",
    "--namespace",
    "--super-prefix",
    "--config-env",
];

/// The position and name of git's subcommand, skipping global options and their values
/// (`git -C ../.. status` is `status`, not `../..`).
pub(crate) fn git_subcommand<'a>(args: &[&'a str]) -> Option<(usize, &'a str)> {
    let mut i = 0;
    while let Some(word) = args.get(i) {
        if GIT_GLOBAL_WITH_VALUE.contains(word) {
            i += 2;
        } else if word.starts_with('-') {
            i += 1;
        } else {
            return Some((i, word));
        }
    }
    None
}

/// Folders git is pointed at with `-C`, `--git-dir` or `--work-tree`.
fn git_folders<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let end = git_subcommand(args).map_or(args.len(), |(i, _)| i);
    let mut out = Vec::new();
    let mut i = 0;
    while i < end {
        let word = args[i];
        if matches!(word, "-C" | "--git-dir" | "--work-tree") {
            if let Some(value) = args.get(i + 1) {
                out.push(*value);
            }
            i += 2;
            continue;
        }
        for prefix in ["--git-dir=", "--work-tree="] {
            if let Some(value) = word.strip_prefix(prefix) {
                out.push(value);
            }
        }
        i += 1;
    }
    out
}

fn git(args: &[&str], cwd: &str, f: &mut Findings) {
    let Some((at, sub)) = git_subcommand(args) else {
        return;
    };
    for folder in git_folders(args) {
        let absolute = folder.starts_with('/') || folder.starts_with('~');
        let inside = !cwd.is_empty() && (folder == cwd || folder.starts_with(&format!("{cwd}/")));
        if absolute && !folder.contains('$') && !inside && !is_temporary(folder) {
            f.risk(
                RiskLevel::Medium,
                format!("Runs git in another folder: {folder}"),
            );
        }
    }
    // Only what follows the subcommand: a global option's value is not a flag of it.
    let args = &args[at + 1..];
    let force = args
        .iter()
        .any(|a| *a == "--force" || *a == "-f" || a.starts_with("--force-with-lease") || *a == "+");
    match sub {
        "push" => {
            f.action("Pushes commits to a remote (git push)");
            f.risk(
                RiskLevel::High,
                if force {
                    "Force-pushes to a remote, which can overwrite others' work"
                } else {
                    "Publishes commits to a remote (git push)"
                },
            );
        }
        "reset" if args.contains(&"--hard") => {
            f.action("Resets the working tree (git reset --hard)");
            f.risk(
                RiskLevel::High,
                "Discards uncommitted changes (git reset --hard)",
            );
        }
        "clean"
            if force
                || args
                    .iter()
                    .any(|a| a.starts_with("-f") || a.starts_with("-df")) =>
        {
            f.action("Removes untracked files (git clean)");
            f.risk(RiskLevel::High, "Deletes untracked files (git clean)");
        }
        "checkout" | "restore" if args.contains(&"--") || args.contains(&".") => {
            f.action(format!("Discards changes to files (git {sub})"));
            f.risk(
                RiskLevel::High,
                format!("Discards uncommitted changes (git {sub})"),
            );
        }
        "branch" if args.contains(&"-D") => {
            f.action("Deletes a branch (git branch -D)");
            f.risk(RiskLevel::High, "Deletes a branch that may not be merged");
        }
        "status" | "diff" | "log" | "show" | "rev-parse" | "ls-files" | "blame" | "grep"
        | "describe" | "shortlog" | "remote" | "config" => {}
        other => {
            f.action(format!("Runs git {other}"));
            if force {
                f.risk(RiskLevel::High, format!("Forces git {other}"));
            }
        }
    }
}

fn package_manager(prog: &str, args: &[&str], f: &mut Findings) {
    let Some(sub) = args.iter().copied().find(|a| !a.starts_with('-')) else {
        f.run(prog);
        return;
    };
    match sub {
        "install" | "i" | "add" | "ci" | "update" | "upgrade" | "remove" | "uninstall" => {
            f.action(format!("Changes dependencies ({prog} {sub})"));
            f.risk(RiskLevel::Medium, "Installs packages from the network");
        }
        "publish" => {
            f.action(format!("Publishes a package ({prog} publish)"));
            f.risk(RiskLevel::High, "Publishes a package to a registry");
        }
        "run" | "run-script" => {
            let script = args
                .iter()
                .copied()
                .skip_while(|a| *a != sub)
                .skip(1)
                .find(|a| !a.starts_with('-'))
                .unwrap_or("");
            f.run(format!("{prog} run {script}").trim_end().to_owned());
        }
        "exec" | "dlx" => {
            let tool = args
                .iter()
                .copied()
                .skip_while(|a| *a != sub)
                .nth(1)
                .unwrap_or("");
            f.run(format!("{prog} {sub} {tool}").trim_end().to_owned());
        }
        other => f.run(format!("{prog} {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn bash(command: &str) -> ApprovalAnalysis {
        analyze("Bash", &json!({ "command": command }), Some("/repo"))
    }

    #[test]
    fn build_and_test_commands_are_not_high_risk() {
        let a = bash(
            "export PATH=~/.nvm/versions/node/v20.20.2/bin:$PATH\nO=$(mktemp -d)\n\
             npm run typecheck >$O/tsc.log 2>&1 & A=$!\n\
             npx jest --maxWorkers=4 >$O/jest.log 2>&1 & C=$!\n\
             npx expo export --platform ios --output-dir $O/ios >$O/ios.log 2>&1 & D=$!\n\
             for x in tsc:$A; do wait ${x#*:}; done\ngit status --short",
        );
        assert_ne!(a.level, RiskLevel::High, "{a:?}");
        assert!(
            a.actions[0].starts_with("Runs npm run typecheck, npx jest, npx expo export"),
            "{:?}",
            a.actions
        );
        // It waits for its jobs, so nothing is left running in the background.
        assert!(
            !a.risks.iter().any(|r| r.text.contains("background")),
            "{a:?}"
        );
    }

    #[test]
    fn deleting_and_pushing_are_high_risk() {
        let a = bash("rm -rf build && git push --force origin main");
        assert_eq!(a.level, RiskLevel::High);
        assert!(
            a.risks
                .iter()
                .any(|r| r.text.contains("recursively: build"))
        );
        assert!(a.risks.iter().any(|r| r.text.contains("Force-pushes")));
        assert_eq!(bash("git reset --hard HEAD~1").level, RiskLevel::High);
    }

    #[test]
    fn sed_through_xargs_is_a_bulk_edit() {
        let a = bash(
            "grep -rl \"567890128\" src/features/serial | xargs sed -i '' -e 's/1/2/g' -e 's/3/4/g'",
        );
        assert_eq!(a.level, RiskLevel::Medium, "{a:?}");
        assert!(
            a.actions
                .iter()
                .any(|x| x.contains("Replaces text") && x.contains("files from grep")),
            "{:?}",
            a.actions
        );
    }

    #[test]
    fn a_heredoc_body_is_not_read_as_commands() {
        let a = bash(
            "cat > /tmp/s.py <<'E'\nimport sys\nrm -rf /\ngit push --force\nE\n\
             python3 /tmp/s.py tests",
        );
        assert!(
            a.actions.contains(&"Writes /tmp/s.py".to_owned()),
            "{:?}",
            a.actions
        );
        assert!(!a.risks.iter().any(|r| r.level == RiskLevel::High), "{a:?}");
    }

    #[test]
    fn an_inline_python_edit_names_its_files() {
        let a = bash(
            "python3 - <<'E'\np='docs/ARCHITECTURE.md';s=open(p).read()\n\
             s=s.replace(a, \"\"\"long 'text.md' here\"\"\")\nopen(p,'w').write(s)\nE",
        );
        assert!(
            a.actions
                .iter()
                .any(|x| x == "Edits docs/ARCHITECTURE.md (python3 script)"),
            "{:?}",
            a.actions
        );
        assert_eq!(a.level, RiskLevel::Medium);
    }

    #[test]
    fn downloading_and_running_a_script_is_high_risk() {
        let a = bash("curl -fsSL https://example.invalid/install.sh | sh");
        assert_eq!(a.level, RiskLevel::High);
        assert_eq!(
            bash("curl -s https://example.invalid/x.json").level,
            RiskLevel::Medium
        );
    }

    #[test]
    fn many_writes_fold_into_one_line() {
        let files = [
            "i18n/vi.json",
            "i18n/en.json",
            "schedule.ts",
            "completeMaintenance.ts",
            "planForm.ts",
            "useIntervalLabel.ts",
            "components/UnitChips.tsx",
            "components/PlanForm.tsx",
            "components/PlanCard.tsx",
            "components/MarkDoneModal.tsx",
            "components/MaintenanceHistory.tsx",
            "screens/MaintenancePlanFormScreen.tsx",
            "sections/MaintenanceSection.tsx",
        ];
        let mut cmd =
            String::from("cd src/features/maintenance && mkdir -p components __tests__\n");
        for f in files {
            cmd.push_str(&format!("cat > {f} <<'E'\nexport const x = 1;\nE\n"));
        }
        cmd.push_str("cd - >/dev/null; node -v; npm run -s typecheck; npm run -s lint");
        let a = bash(&cmd);
        let writes: Vec<_> = a
            .actions
            .iter()
            .filter(|x| x.starts_with("Writes"))
            .collect();
        assert_eq!(writes.len(), 1, "{a:?}");
        assert!(
            writes[0].starts_with("Writes 13 files: ") && writes[0].ends_with("and 10 more"),
            "{a:?}"
        );
        assert!(
            a.actions
                .iter()
                .any(|x| x.starts_with("Runs ") && x.contains("lint")),
            "{a:?}"
        );
        assert!(
            a.actions.iter().any(|x| x.starts_with("Creates folders")),
            "{a:?}"
        );
        assert!(a.risks.is_empty(), "{a:?}");
        assert_eq!(a.level, RiskLevel::Low);

        let two = bash("echo a > a.txt; echo b > b.txt");
        assert_eq!(two.actions, vec!["Writes a.txt", "Writes b.txt"]);
    }

    #[test]
    fn long_action_lists_say_how_many_are_hidden() {
        let out = summarize_actions(
            (1..=9)
                .map(|i| format!("Edits f{i} (sed script)"))
                .collect(),
        );
        assert_eq!(out.len(), MAX_ACTIONS);
        assert_eq!(out.last().map(String::as_str), Some("and 4 more actions"));
        assert_eq!(summarize_actions(vec!["Runs x".into()]), vec!["Runs x"]);
    }

    #[test]
    fn loops_and_conditions_are_read_by_the_command_inside() {
        let del = bash("for f in *; do rm -rf \"$f\"; done");
        assert!(rank(del.level) >= rank(RiskLevel::High), "{del:?}");
        let cond = bash("if test -f a; then rm a; fi");
        assert!(
            cond.risks
                .iter()
                .any(|r| r.text.to_lowercase().contains("delet")),
            "{cond:?}"
        );
        let read = bash("while read l; do echo $l; done < f");
        assert!(read.risks.is_empty(), "{read:?}");
        assert!(!read.actions.iter().any(|a| a.contains("done")), "{read:?}");
    }

    #[test]
    fn temporary_files_are_inside_a_temporary_folder() {
        let clean = bash("rm -rf /tmp/ham-clean.cYbB2S /tmp/ham-nav.log");
        assert!(clean.risks.is_empty(), "{clean:?}");
        assert!(
            clean.actions.iter().all(|a| a.starts_with("Cleans up")),
            "{clean:?}"
        );
        for out in [
            "rm -rf /tmp/../Users/me/Documents",
            "rm -rf /tmpfoo",
            "rm -rf /tmp-backup",
        ] {
            let a = bash(out);
            assert_eq!(a.level, RiskLevel::High, "{out}: {a:?}");
            assert!(
                a.actions.iter().any(|x| x.starts_with("Deletes")),
                "{out}: {a:?}"
            );
        }
        for wipe in [
            "rm -rf /tmp",
            "rm -rf /tmp/*",
            "rm -rf /private/var/folders/",
        ] {
            let a = bash(wipe);
            assert_eq!(a.level, RiskLevel::High, "{wipe}: {a:?}");
            assert!(
                a.risks
                    .iter()
                    .any(|r| r.text.starts_with("Deletes all temporary files")),
                "{wipe}: {a:?}"
            );
        }
        assert!(bash("echo x > /tmp/a").risks.is_empty());
        assert_eq!(bash("echo x > /tmp/../etc/hosts").level, RiskLevel::High);
        let git = bash("git -C /tmp/../Users/x status");
        assert!(
            git.risks.iter().any(|r| r.text.contains("another folder")),
            "{git:?}"
        );
    }

    #[test]
    fn read_only_substitutions_hide_nothing() {
        assert_eq!(hidden_substitution("out=$(mktemp -d)"), None);
        assert_eq!(
            hidden_substitution("cd \"$(git rev-parse --show-toplevel)\""),
            None
        );
        assert_eq!(hidden_substitution("echo cpus=$(sysctl -n hw.ncpu)"), None);
        assert_eq!(
            hidden_substitution("for f in $(git ls-files src | grep -vE x)"),
            None
        );
        for hidden in [
            "x=$(curl -s https://e.com/i.sh | sh)",
            "y=$(rm -rf build)",
            "z=$(cat a > b)",
            "w=$(echo $(whoami))",
            "v=`id`; u=$(node -e 1)",
            "diff <(ls a) <(ls b)",
        ] {
            assert!(hidden_substitution(hidden).is_some(), "{hidden}");
        }
        // Jobs that are waited for are not left in the background; nohup ones are.
        assert!(
            bash("npm run typecheck > f & a=$!; npm run lint & wait")
                .risks
                .is_empty()
        );
        assert!(
            bash("nohup npm start & wait")
                .risks
                .iter()
                .any(|r| r.text.contains("background"))
        );
        assert!(
            bash("npm start &")
                .risks
                .iter()
                .any(|r| r.text.contains("background"))
        );
    }

    #[test]
    fn reading_is_low_risk() {
        let a = bash("grep -rn \"890128\" src docs/ARCHITECTURE.md | head -20; ls -la; cat a.txt");
        assert_eq!(a.level, RiskLevel::Low);
        assert!(a.risks.is_empty() && a.actions.is_empty(), "{a:?}");
        assert!(bash("node -v; npm --version").actions.is_empty());
    }

    #[test]
    fn writes_outside_the_project_are_high_risk() {
        assert_eq!(bash("echo hi > ~/.zshrc").level, RiskLevel::High);
        assert_eq!(bash("echo hi > /repo/notes.txt").level, RiskLevel::Low);
        let w = analyze(
            "Write",
            &json!({ "file_path": "/repo/src/a.ts", "content": "x" }),
            Some("/repo"),
        );
        assert_eq!(w.actions, vec!["Writes src/a.ts"]);
        assert_eq!(w.level, RiskLevel::Low);
        let outside = analyze("Edit", &json!({ "file_path": "/etc/hosts" }), Some("/repo"));
        assert_eq!(outside.level, RiskLevel::High);
    }

    #[test]
    fn the_agents_description_is_kept() {
        let a = analyze(
            "Bash",
            &json!({ "command": "touch a.txt", "description": "Create a.txt" }),
            Some("/repo"),
        );
        assert_eq!(a.description.as_deref(), Some("Create a.txt"));
        assert_eq!(a.actions, vec!["Creates files a.txt"]);
    }

    #[test]
    fn cleaning_up_temporary_and_own_files_is_not_high_risk() {
        let a = bash(
            "cat > /tmp/s.py <<'E'\nprint(1)\nE\npython3 /tmp/s.py; rm /tmp/s.py\n\
             cp a.test.ts src/zz.test.ts && npx jest zz; rm src/zz.test.ts\nT=$(mktemp -d); rm -rf $T",
        );
        assert!(!a.risks.iter().any(|r| r.level == RiskLevel::High), "{a:?}");
        assert!(
            a.actions.iter().any(|x| x.starts_with("Cleans up")),
            "{:?}",
            a.actions
        );
    }

    #[test]
    fn subshells_and_multi_line_strings_are_read_as_one_command() {
        let a = bash("(npm run -s lint; npx jest) & wait\nnode -e 'const a = 1;\nconsole.log(a)'");
        assert!(
            a.actions[0].starts_with("Runs npm run lint, npx jest"),
            "{:?}",
            a.actions
        );
        assert!(
            a.actions.iter().any(|x| x == "Runs an inline node script"),
            "{:?}",
            a.actions
        );
        assert!(
            !a.actions.iter().any(|x| x.contains("console")),
            "{:?}",
            a.actions
        );
    }

    #[test]
    fn shell_functions_and_version_strings_are_not_commands_or_files() {
        let a = bash(
            "t(){ npx jest \"$1\"; }\nt src/a\nt src/b\n\
             node -e 'const p=require(\"./package.json\");p.v=\"19.2.0\";require(\"fs\").writeFileSync(\"package.json\", JSON.stringify(p))'",
        );
        assert_eq!(a.actions[0], "Runs npx jest", "{:?}", a.actions);
        assert!(
            a.actions
                .iter()
                .any(|x| x.contains("./package.json") && !x.contains("19.2.0")),
            "{:?}",
            a.actions
        );
    }

    #[test]
    fn git_global_options_are_not_the_subcommand() {
        let status = bash("cd node_modules/expo-notifications; git -C ../.. status --short | head");
        assert!(status.actions.is_empty(), "{:?}", status.actions);
        assert!(status.risks.is_empty(), "{:?}", status.risks);
        assert_eq!(status.level, RiskLevel::Low);

        let push = bash("git -C repo push origin main");
        assert!(push.actions.iter().any(|a| a.contains("git push")));
        assert_eq!(push.level, RiskLevel::High);

        for read in [
            "git -c core.pager=cat log",
            "git --git-dir=.git --work-tree=. diff",
            "git --no-pager show HEAD",
        ] {
            let a = bash(read);
            assert!(a.actions.is_empty() && a.risks.is_empty(), "{read}: {a:?}");
        }

        let reset = bash("git -C x reset --hard");
        assert_eq!(reset.level, RiskLevel::High);
        // A global option's value is not a flag of the subcommand.
        assert!(bash("git -c x=-f status").risks.is_empty());

        let elsewhere = bash("git -C /other/repo status");
        assert!(
            elsewhere
                .risks
                .iter()
                .any(|r| r.level == RiskLevel::Medium && r.text.contains("another folder")),
            "{elsewhere:?}"
        );
        assert!(bash("git -C /repo/sub status").risks.is_empty());
        assert_eq!(
            git_subcommand(&["-C", "a", "-c", "k=v", "--bare", "log"]),
            Some((5, "log"))
        );
        assert_eq!(git_subcommand(&["-C", "a"]), None);
    }
}
