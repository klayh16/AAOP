//! A short note appended to the system prompt of agents whose permission requests reach AAOP.
//! It steers them toward commands AAOP can read, so fewer requests wait for a person. It is
//! advice: AAOP still judges every request on its own.

pub const GUIDANCE: &str = "AAOP, the app running this session, approves your tool calls. \
It can check simple commands automatically, so prefer: the Edit and Write tools for file \
changes (a script only for large or repetitive edits); one plain command per step, without \
$(...), backticks, heredocs or background jobs unless they are needed; the project's own \
scripts for checks (npm run typecheck, npm test); git commits, pushes and network installs as \
separate commands. Never change files outside the working directory.";
