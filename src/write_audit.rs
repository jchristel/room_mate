//! The record of what the MCP server's write tools did: one JSON line per attempt, kept with the project settings.
//!
//! **Why a file and not only a log line.** A write tool lets a model change a project, and the question afterwards is
//! "what did it change, and when?", which has to be answerable after the process that asked has gone. The line says the
//! tool, the project, the route it was forwarded to and how the server answered, never the body: a body can be a whole
//! report or filter set, and what it changed is on the document itself. A refused or failed attempt is recorded too, since
//! "it tried and was refused" is part of the answer.
//!
//! ```text
//! <projects_dir>/audit/mcp-writes.jsonl     append-only, one line per attempt
//! ```
//!
//! Append only and never read back by the server. A failure to write the line is logged and never fails the write it
//! describes: the audit is a record of the change, not a gate on it.

use std::io::Write;
use std::path::Path;

use serde::Serialize;

/// One attempt, as written.
#[derive(Debug, Serialize)]
pub struct WriteRecord<'a> {
    /// RFC 3339, UTC.
    pub at: String,
    /// The MCP tool that was called.
    pub tool: &'a str,
    pub project: &'a str,
    /// `PUT`, `POST` or `DELETE`, and the server route it was sent to.
    pub method: &'a str,
    pub route: &'a str,
    /// The HTTP status the server answered, or `None` when it could not be reached.
    pub status: Option<u16>,
}

impl<'a> WriteRecord<'a> {
    pub fn new(tool: &'a str, project: &'a str, method: &'a str, route: &'a str, status: Option<u16>) -> Self {
        Self { at: chrono::Utc::now().to_rfc3339(), tool, project, method, route, status }
    }
}

/// Append `record` to the project settings directory's audit file, creating it on first use.
pub fn append(projects_dir: &Path, record: &WriteRecord<'_>) {
    if let Err(e) = try_append(projects_dir, record) {
        tracing::warn!("could not record an MCP write in the audit file: {e}");
    }
}

fn try_append(projects_dir: &Path, record: &WriteRecord<'_>) -> std::io::Result<()> {
    let dir = projects_dir.join("audit");
    std::fs::create_dir_all(&dir)?;
    let mut line = serde_json::to_string(record).map_err(std::io::Error::other)?;
    line.push('\n');
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("mcp-writes.jsonl"))?;
    file.write_all(line.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_each_attempt_is_one_line_and_a_refusal_is_kept() {
        let dir = std::env::temp_dir().join(format!("roommate-audit-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();

        append(
            &dir,
            &WriteRecord::new("save_filter_set", "House A", "PUT", "/api/filters/projects/House%20A/x", Some(200)),
        );
        append(
            &dir,
            &WriteRecord::new("delete_saved_report", "House A", "DELETE", "/api/reports/projects/House%20A/y", None),
        );

        let text = std::fs::read_to_string(dir.join("audit").join("mcp-writes.jsonl")).unwrap();
        let lines: Vec<serde_json::Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["tool"], "save_filter_set");
        assert_eq!(lines[0]["status"], 200);
        assert!(lines[1]["status"].is_null(), "an unreachable server is a null status, not a missing line");
        assert!(lines[0]["at"].as_str().unwrap().ends_with("+00:00"));

        std::fs::remove_dir_all(&dir).ok();
    }
}
