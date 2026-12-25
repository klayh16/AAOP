//! Session log tailer (TDS §8.2). Reads each session's stdout/stderr files from the stored
//! offsets, parses complete lines and ingests events + new offsets in one transaction.
//! Re-reading a range is harmless: every event has a session-scoped dedupe key.

use std::fs::File;
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::Path;

use rusqlite::Connection;

use crate::domain::entities::{EventSource, NewAgentEvent};
use crate::domain::session::SessionStatus;
use crate::error::{AppError, AppResult};
use crate::infrastructure::database::ingest::{
    IngestBatch, IngestOutcome, LogOffsets, SessionProjection, ingest_batch,
};
use crate::infrastructure::database::sessions;
use crate::providers::{ParsedEvent, ProviderAdapter};

/// Upper bound read per stream per poll, so a huge log never sits in memory at once.
pub const MAX_CHUNK: usize = 1024 * 1024;

struct Line {
    offset: u64,
    text: String,
}

/// Complete lines from `offset`, and the offset after the last one consumed. With `final_pass`
/// a trailing line without a newline is consumed too (the writer is gone).
fn read_lines(path: &Path, offset: u64, final_pass: bool) -> AppResult<(Vec<Line>, u64)> {
    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok((Vec::new(), offset)),
        Err(e) => {
            return Err(AppError::Process(format!(
                "cannot read {}: {e}",
                path.display()
            )));
        }
    };
    file.seek(SeekFrom::Start(offset))
        .map_err(|e| AppError::Process(format!("seek failed: {e}")))?;
    let mut buf = Vec::new();
    file.take(MAX_CHUNK as u64)
        .read_to_end(&mut buf)
        .map_err(|e| AppError::Process(format!("read failed: {e}")))?;

    let usable = match buf.iter().rposition(|b| *b == b'\n') {
        Some(last) => last + 1,
        // A line longer than one chunk is taken as it is rather than stalling forever.
        None if final_pass || buf.len() == MAX_CHUNK => buf.len(),
        None => 0,
    };
    let usable = if final_pass { buf.len() } else { usable };

    let mut lines = Vec::new();
    let mut start = 0;
    while start < usable {
        let end = buf[start..usable]
            .iter()
            .position(|b| *b == b'\n')
            .map_or(usable, |i| start + i);
        let raw = &buf[start..end];
        let raw = raw.strip_suffix(b"\r").unwrap_or(raw);
        lines.push(Line {
            offset: offset + start as u64,
            text: String::from_utf8_lossy(raw).into_owned(),
        });
        start = end + 1;
    }
    Ok((lines, offset + usable as u64))
}

/// Reads whatever is new for one session and ingests it. Returns `None` when nothing was new.
pub fn poll_session(
    conn: &mut Connection,
    session_id: &str,
    adapter: &dyn ProviderAdapter,
    final_pass: bool,
) -> AppResult<Option<IngestOutcome>> {
    let session = sessions::get(conn, session_id)?;
    let (Some(stdout_path), Some(stderr_path)) = (
        session.stdout_log_path.as_deref(),
        session.stderr_log_path.as_deref(),
    ) else {
        return Ok(None);
    };
    let stdout_from = u64::try_from(session.stdout_offset).unwrap_or(0);
    let stderr_from = u64::try_from(session.stderr_offset).unwrap_or(0);
    let (out_lines, out_to) = read_lines(Path::new(stdout_path), stdout_from, final_pass)?;
    let (err_lines, err_to) = read_lines(Path::new(stderr_path), stderr_from, final_pass)?;
    if out_to == stdout_from && err_to == stderr_from {
        return Ok(None);
    }

    let task_id = sessions::primary_task_id(conn, session_id)?;
    let provider = adapter.provider();
    let to_event = |event: ParsedEvent, source: EventSource, key: String| NewAgentEvent {
        task_id: task_id.clone(),
        provider,
        provider_event_id: event.provider_event_id,
        event_type: event.event_type,
        source,
        occurred_at: event.occurred_at,
        summary: event.summary,
        payload: event.payload,
        raw_payload_ref: None,
        dedupe_key: Some(key),
    };

    let mut events = Vec::new();
    let mut projection = SessionProjection::default();
    for line in &out_lines {
        let parsed = adapter.parse_stdout_line(&line.text);
        for (index, event) in parsed.events.into_iter().enumerate() {
            // Provider ids make duplicate provider lines collapse; otherwise the byte offset is
            // stable because the file is append-only.
            let key = match &event.provider_event_id {
                Some(id) => format!("{session_id}:id:{id}:{index}"),
                None => format!("{session_id}:stdout:{}:{index}", line.offset),
            };
            events.push(to_event(event, EventSource::Stdout, key));
        }
        projection.provider_session_id = parsed
            .provider_session_id
            .or(projection.provider_session_id);
        projection.model_name = parsed.model_name.or(projection.model_name);
        projection.usage = parsed.usage.or(projection.usage);
    }
    for line in &err_lines {
        if let Some(event) = adapter.parse_stderr_line(&line.text) {
            let key = format!("{session_id}:stderr:{}", line.offset);
            events.push(to_event(event, EventSource::Stderr, key));
        }
    }
    // The first stdout output shows the provider is up (TDS §6.2: starting -> running).
    if session.status == SessionStatus::Starting && !out_lines.is_empty() {
        projection.status = Some(SessionStatus::Running);
    }

    let outcome = ingest_batch(
        conn,
        session_id,
        &IngestBatch {
            events,
            offsets: Some(LogOffsets {
                stdout: i64::try_from(out_to).unwrap_or(i64::MAX),
                stderr: i64::try_from(err_to).unwrap_or(i64::MAX),
            }),
            projection,
        },
    )?;
    Ok(Some(outcome))
}

/// Most chunks read in one drain: 10 GB at `MAX_CHUNK`, so a drain always ends.
const MAX_DRAIN_CHUNKS: usize = 10_000;

/// Reads everything left in a session's logs once its process is gone, chunk by chunk, then
/// takes a last line that has no newline. One final poll reads at most `MAX_CHUNK`, so a log
/// with more left than that (an agent that read a large image, say) would otherwise be decided
/// without its final result. Returns the last outcome, or `None` when nothing was new.
pub fn drain_session(
    conn: &mut Connection,
    session_id: &str,
    adapter: &dyn ProviderAdapter,
) -> AppResult<Option<IngestOutcome>> {
    let mut last = None;
    for _ in 0..MAX_DRAIN_CHUNKS {
        match poll_session(conn, session_id, adapter, false)? {
            Some(outcome) => last = Some(outcome),
            None => break,
        }
    }
    if let Some(outcome) = poll_session(conn, session_id, adapter, true)? {
        last = Some(outcome);
    }
    Ok(last)
}

/// Whether a session's stdout log has bytes AAOP has not read yet.
pub fn has_unread_output(session: &crate::domain::session::AgentSession) -> bool {
    let Some(path) = session.stdout_log_path.as_deref() else {
        return false;
    };
    let read = u64::try_from(session.stdout_offset).unwrap_or(0);
    std::fs::metadata(path).is_ok_and(|m| m.len() > read)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::domain::new_id;
    use crate::infrastructure::database::events::list_for_session;
    use crate::infrastructure::database::sessions::fixtures;
    use crate::infrastructure::database::test_support::db;
    use crate::providers::claude_code::ClaudeCodeAdapter;

    const FIXTURE: &str = include_str!("../providers/claude_code/fixtures/stream-2.1.353.jsonl");

    struct Setup {
        _dir: tempfile::TempDir,
        conn: Connection,
        session_id: String,
        stdout: std::path::PathBuf,
        stderr: std::path::PathBuf,
    }

    fn setup() -> Setup {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = db();
        let stdout = dir.path().join("stdout.log");
        let stderr = dir.path().join("stderr.log");
        let mut new = fixtures::managed();
        new.id = new_id();
        new.stdout_log_path = Some(stdout.to_string_lossy().into_owned());
        new.stderr_log_path = Some(stderr.to_string_lossy().into_owned());
        let session = sessions::insert(&conn, &new).expect("session");
        Setup {
            _dir: dir,
            conn,
            session_id: session.id,
            stdout,
            stderr,
        }
    }

    fn append(path: &Path, text: &str) {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .expect("open");
        f.write_all(text.as_bytes()).expect("write");
    }

    #[test]
    fn ingests_the_real_stream_once() {
        let mut s = setup();
        append(&s.stdout, FIXTURE);
        let out = poll_session(&mut s.conn, &s.session_id, &ClaudeCodeAdapter, false)
            .expect("poll")
            .expect("new data");
        assert_eq!(out.inserted, 10);
        assert_eq!(out.session.status, SessionStatus::Running);
        assert_eq!(out.session.stdout_offset as usize, FIXTURE.len());
        assert_eq!(out.session.model_name.as_deref(), Some("claude-opus-5-5"));
        assert!(out.session.usage.is_some());
        // Nothing new: no write at all.
        assert!(
            poll_session(&mut s.conn, &s.session_id, &ClaudeCodeAdapter, false)
                .expect("poll")
                .is_none()
        );
    }

    #[test]
    fn partial_line_waits_for_its_newline() {
        let mut s = setup();
        let first = FIXTURE.lines().next().expect("line");
        let (head, tail) = first.split_at(40);
        append(&s.stdout, head);
        assert!(
            poll_session(&mut s.conn, &s.session_id, &ClaudeCodeAdapter, false)
                .expect("poll")
                .is_none()
        );
        append(&s.stdout, &format!("{tail}\n"));
        let out = poll_session(&mut s.conn, &s.session_id, &ClaudeCodeAdapter, false)
            .expect("poll")
            .expect("line");
        assert_eq!(out.inserted, 1);
        let events = list_for_session(&s.conn, &s.session_id, 0, 10).expect("events");
        assert_eq!(events[0].event_type, "session.started");
    }

    #[test]
    fn drain_reads_past_a_line_longer_than_a_chunk() {
        let mut s = setup();
        append(&s.stdout, FIXTURE);
        // An image read back as base64 on one line, longer than one chunk.
        let huge = format!(
            "{{\"type\":\"user\",\"message\":{{\"content\":\"{}\"}}}}\n",
            "A".repeat(MAX_CHUNK + MAX_CHUNK / 2)
        );
        append(&s.stdout, &huge);
        // A normal line that straddles the next chunk boundary, then the final result.
        append(
            &s.stdout,
            "{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"result\":\"Done, nothing run.\",\"session_id\":\"x\"}\n",
        );
        let size = std::fs::metadata(&s.stdout).expect("size").len();
        // One final poll alone stops after one chunk.
        drain_session(&mut s.conn, &s.session_id, &ClaudeCodeAdapter).expect("drain");
        let session = sessions::get(&s.conn, &s.session_id).expect("session");
        assert_eq!(session.stdout_offset as u64, size);
        assert!(!has_unread_output(&session));
        assert_eq!(
            crate::infrastructure::database::events::final_result(&s.conn, &s.session_id)
                .expect("result"),
            Some(true)
        );
    }

    #[test]
    fn a_line_across_a_chunk_boundary_is_not_cut() {
        let mut s = setup();
        // Pad so that the result line starts just before the 1 MB boundary.
        let filler_line = format!("{}\n", "x".repeat(MAX_CHUNK - 40));
        append(&s.stdout, &filler_line);
        append(
            &s.stdout,
            "{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"result\":\"ok\",\"session_id\":\"x\"}\n",
        );
        drain_session(&mut s.conn, &s.session_id, &ClaudeCodeAdapter).expect("drain");
        assert_eq!(
            crate::infrastructure::database::events::final_result(&s.conn, &s.session_id)
                .expect("result"),
            Some(true)
        );
    }

    #[test]
    fn final_pass_takes_an_unterminated_last_line() {
        let mut s = setup();
        append(&s.stdout, "not json at all");
        assert!(
            poll_session(&mut s.conn, &s.session_id, &ClaudeCodeAdapter, false)
                .expect("poll")
                .is_none()
        );
        let out = poll_session(&mut s.conn, &s.session_id, &ClaudeCodeAdapter, true)
            .expect("poll")
            .expect("line");
        assert_eq!(out.inserted, 1);
        assert_eq!(out.session.stdout_offset, 15);
    }

    #[test]
    fn duplicate_provider_lines_and_stderr() {
        let mut s = setup();
        let line = FIXTURE.lines().nth(9).expect("assistant text line");
        append(&s.stdout, &format!("{line}\n{line}\n"));
        append(&s.stderr, "warning: odd\n\n");
        let out = poll_session(&mut s.conn, &s.session_id, &ClaudeCodeAdapter, false)
            .expect("poll")
            .expect("data");
        assert_eq!(out.inserted, 2, "one assistant event + one stderr warning");
        assert_eq!(out.duplicates, 1);
        assert_eq!(out.session.stderr_offset, 14);
    }

    #[test]
    fn re_polling_after_a_crash_between_read_and_commit_adds_nothing() {
        let mut s = setup();
        append(&s.stdout, FIXTURE);
        poll_session(&mut s.conn, &s.session_id, &ClaudeCodeAdapter, false).expect("poll");
        // Simulate offsets that were never committed: re-read everything from zero.
        s.conn
            .execute(
                "UPDATE agent_sessions SET stdout_offset = 0 WHERE id = ?1",
                [&s.session_id],
            )
            .expect("reset");
        let out = poll_session(&mut s.conn, &s.session_id, &ClaudeCodeAdapter, false)
            .expect("poll")
            .expect("data");
        assert_eq!((out.inserted, out.duplicates), (0, 10));
    }
}
