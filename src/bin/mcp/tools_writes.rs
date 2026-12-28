//! MCP tools: the writes. Each FORWARDS to the running HTTP server, which stays the single writer and the one place a
//! document is validated; this process stores nothing itself (see the module doc of `main.rs`).
//!
//! **Off unless `--allow-writes`**, over stdio as well as over HTTP: a model changing a project is not the same act as
//! the user reading it, and the switch is the user's. Every attempt, allowed through or refused by the server, is
//! recorded in `<project settings>/audit/mcp-writes.jsonl` (`roommate::write_audit`).
//!
//! **Not here, on purpose:** everything Revit pushes (the ingest routes and the Revit-side pushes of blueprints and
//! sheets). That data is the model's, and an assistant has no business replacing it.

use super::*;

impl RoommateMcp {
    /// Send one write to the HTTP server and return its answer. The gate, the audit line and the translation of the
    /// server's answer are written once, here, so a new write tool is its route and its body and nothing else.
    ///
    /// The server's rejection text is the real validator, so it is passed on verbatim as a caller-addressable error.
    pub(super) async fn forward_write(
        &self,
        tool: &str,
        project: &str,
        method: reqwest::Method,
        route: String,
        body: Option<serde_json::Value>,
    ) -> Result<CallToolResult, McpError> {
        if !self.allow_writes {
            return Err(McpError::invalid_params(
                format!("{tool} is turned off on this server (start it with --allow-writes to enable the write tools)"),
                None,
            ));
        }
        let url = format!("{}{}", self.server_url.trim_end_matches('/'), route);
        let mut request = reqwest::Client::new().request(method.clone(), &url);
        if let Some(body) = &body {
            request = request.header("Content-Type", "application/json").body(body.to_string());
        }
        let sent = request.send().await;
        let status = sent.as_ref().ok().map(|r| r.status().as_u16());
        if let Ok(dir) = self.projects_dir() {
            roommate::write_audit::append(
                &dir,
                &roommate::write_audit::WriteRecord::new(tool, project, method.as_str(), &route, status),
            );
        }
        let response = sent.map_err(|e| {
            McpError::internal_error(
                format!(
                    "the roommate HTTP server is not reachable at {} ({e}) -- start it (it is the single writer) and retry",
                    self.server_url
                ),
                None,
            )
        })?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        if status.is_success() {
            let text = if text.is_empty() { "{\"ok\":true}".to_string() } else { text };
            Ok(CallToolResult::success(vec![ContentBlock::text(text)]))
        } else {
            Err(McpError::invalid_params(format!("server answered {status}: {text}"), None))
        }
    }
}

#[tool_router(router = tool_router_writes, vis = "pub(super)")]
impl RoommateMcp {
    /// Save a filter set -- `PUT /api/filters/projects/{project}/{set}`.
    #[tool(
        description = "Save a plan filter set for a project, so people can load it in the viewer's Filters menu. A set is a name and a list of filters (the rules the viewer's Filters menu holds: entity, conditions, action, colour, target). The id comes from the name, so saving under a name that exists REPLACES that set; read the existing one first with get_saved_filter_set when that matters. Pass filters as get_saved_filter_set returns them; the viewer repairs or drops anything it does not recognise when it loads. At most 40 filters. Off unless the server was started with --allow-writes."
    )]
    async fn save_filter_set(
        &self,
        Parameters(p): Parameters<SaveFilterSetParams>,
    ) -> Result<CallToolResult, McpError> {
        let id = filters_api::id_for_name(&p.name);
        let route = format!("/api/filters/projects/{}/{}", urlencode(&p.project), urlencode(&id));
        let body = serde_json::json!({ "id": id, "name": p.name, "filters": p.filters });
        self.forward_write("save_filter_set", &p.project, reqwest::Method::PUT, route, Some(body))
            .await
    }

    /// Delete a filter set -- `DELETE /api/filters/projects/{project}/{set}`.
    #[tool(
        description = "Delete one saved filter set (by the id list_saved_filter_sets gives) for everyone who uses the project. There is no undo: read it with get_saved_filter_set first if it may be wanted again. Off unless the server was started with --allow-writes."
    )]
    async fn delete_saved_filter_set(
        &self,
        Parameters(p): Parameters<SavedFilterSetParams>,
    ) -> Result<CallToolResult, McpError> {
        let route = format!("/api/filters/projects/{}/{}", urlencode(&p.project), urlencode(&p.set));
        self.forward_write("delete_saved_filter_set", &p.project, reqwest::Method::DELETE, route, None)
            .await
    }

    /// Save a report -- `PUT /api/reports/projects/{project}/{report}`.
    #[tool(
        description = "Save a report definition for a project, so it appears on the reports page. `report` is the definition as get_saved_report returns it: `id` (path-safe; it is the file name, and saving an existing id REPLACES that report), `name`, `entity`, and the columns, measures, filters and shape build_report takes. The server validates it and its answer is passed on verbatim. Use list_report_columns for what an entity may name, and build_report to check the report before saving it. Off unless the server was started with --allow-writes."
    )]
    async fn save_report(&self, Parameters(p): Parameters<SaveReportParams>) -> Result<CallToolResult, McpError> {
        let Some(id) = p.report.get("id").and_then(|v| v.as_str()).map(str::to_string) else {
            return Err(McpError::invalid_params("the report needs an `id`", None));
        };
        let route = format!("/api/reports/projects/{}/{}", urlencode(&p.project), urlencode(&id));
        self.forward_write("save_report", &p.project, reqwest::Method::PUT, route, Some(p.report))
            .await
    }

    /// Delete a report -- `DELETE /api/reports/projects/{project}/{report}`.
    #[tool(
        description = "Delete one saved report (by the id list_saved_reports gives) for everyone who uses the project. There is no undo: read it with get_saved_report first if it may be wanted again. Off unless the server was started with --allow-writes."
    )]
    async fn delete_saved_report(
        &self,
        Parameters(p): Parameters<SavedReportParams>,
    ) -> Result<CallToolResult, McpError> {
        let route = format!("/api/reports/projects/{}/{}", urlencode(&p.project), urlencode(&p.report));
        self.forward_write("delete_saved_report", &p.project, reqwest::Method::DELETE, route, None)
            .await
    }
}
