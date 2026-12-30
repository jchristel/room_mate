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
        let route = format!("/api/filters/projects/{}/{}", urlencode(&p.project_id), urlencode(&id));
        let body = serde_json::json!({ "id": id, "name": p.name, "filters": p.filters });
        self.forward_write("save_filter_set", &p.project_id, reqwest::Method::PUT, route, Some(body))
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
        let route = format!("/api/filters/projects/{}/{}", urlencode(&p.project_id), urlencode(&p.set));
        self.forward_write("delete_saved_filter_set", &p.project_id, reqwest::Method::DELETE, route, None)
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
        let route = format!("/api/reports/projects/{}/{}", urlencode(&p.project_id), urlencode(&id));
        self.forward_write("save_report", &p.project_id, reqwest::Method::PUT, route, Some(p.report))
            .await
    }

    /// Delete a report -- `DELETE /api/reports/projects/{project}/{report}`.
    #[tool(
        description = "Delete one saved report (by the id list_saved_reports gives) for everyone who uses the project. There is no undo: read it with get_saved_report first if it may be wanted again. Off unless the server was started with --allow-writes."
    )]
    async fn delete_saved_report(
        &self,
        Parameters(p): Parameters<DeleteReportParams>,
    ) -> Result<CallToolResult, McpError> {
        let route = format!("/api/reports/projects/{}/{}", urlencode(&p.project_id), urlencode(&p.report));
        self.forward_write("delete_saved_report", &p.project_id, reqwest::Method::DELETE, route, None)
            .await
    }

    // -- Authored data (tier 2) -------------------------------------------------------------------------------

    /// Save connections -- `PUT /projects/{project}/connections`.
    #[tool(
        description = "Save the project's open zones, vertical links, saved routes, passages and saved reaches (the document list_connections returns). It REPLACES the whole document, and `document.base` must be the `taken_at` you read: if someone saved since, the save is refused (conflict) and you read again, so two editors cannot overwrite each other unseen. Send `zones` and `links` always (left out they are cleared); `routes`, `passages` and `reaches` left out are kept. Off unless the server was started with --allow-writes."
    )]
    async fn save_connections(
        &self,
        Parameters(p): Parameters<SaveConnectionsParams>,
    ) -> Result<CallToolResult, McpError> {
        let route = format!("/projects/{}/connections", urlencode(&p.project_id));
        self.forward_write("save_connections", &p.project_id, reqwest::Method::PUT, route, Some(p.document))
            .await
    }

    /// Assign a blueprint to a room -- `POST /projects/{project}/assignments`.
    #[tool(
        description = "Assign a blueprint to ONE room, replacing the room's existing assignment. An assignment is a REQUEST to place that layout, never a result: nothing is placed in Revit until a task is made and a Revit session runs it. The revision pinned is `revision`, else the blueprint's current one. `overrides` and `additions` left out KEEP the room's existing ones (so assigning again does not clear a person's changes); `[]` clears them. Check the result with audit_assignment. Off unless the server was started with --allow-writes."
    )]
    async fn assign_blueprint(
        &self,
        Parameters(p): Parameters<AssignBlueprintParams>,
    ) -> Result<CallToolResult, McpError> {
        let route = format!("/projects/{}/assignments", urlencode(&p.project_id));
        let mut body = serde_json::json!({ "blueprint_id": p.blueprint_id, "room_id": p.room_id });
        for (key, value) in [
            ("model_id", p.model_id.map(serde_json::Value::from)),
            ("revision", p.revision.map(serde_json::Value::from)),
            ("note", p.note.map(serde_json::Value::from)),
            ("mapping", p.mapping),
            ("overrides", p.overrides.map(serde_json::Value::from)),
            ("additions", p.additions.map(serde_json::Value::from)),
        ] {
            if let Some(value) = value {
                body[key] = value;
            }
        }
        self.forward_write("assign_blueprint", &p.project_id, reqwest::Method::POST, route, Some(body))
            .await
    }

    /// Assign a blueprint to many rooms -- `POST /projects/{project}/assignments/many`.
    #[tool(
        description = "Assign one blueprint to several rooms at once, as assign_blueprint does for one. The answer says what happened to each room (assigned, or why not): a room that cannot take it does not stop the others. Off unless the server was started with --allow-writes."
    )]
    async fn assign_blueprint_to_rooms(
        &self,
        Parameters(p): Parameters<AssignBlueprintManyParams>,
    ) -> Result<CallToolResult, McpError> {
        let route = format!("/projects/{}/assignments/many", urlencode(&p.project_id));
        let body = serde_json::json!({
            "blueprint_id": p.blueprint_id, "room_ids": p.room_ids, "revision": p.revision, "note": p.note
        });
        self.forward_write("assign_blueprint_to_rooms", &p.project_id, reqwest::Method::POST, route, Some(body))
            .await
    }

    /// Dismiss a room task -- `POST /projects/{project}/tasks/{task}/dismiss`.
    ///
    /// **The only room-task write offered, on purpose.** A task is what Revit later writes into the model, and
    /// `tasks_unattended` applies a queued one with nobody at Revit, so a tool that CREATED or re-sent one would be a
    /// path from a chat to a model write. Dismissing only takes a task out of what Revit will be handed: it is the
    /// other direction. Decided 2026-12-28; the rest of the room-task writes are left to the person at Revit.
    #[tool(
        description = "Dismiss one room task (the id list_tasks gives), so Revit is no longer handed it: a queued task is never applied, and the task stays in the list as dismissed. Nothing in the model is changed or undone: a task that already ran keeps what it placed. Dismiss an in_progress task only when its Revit session is gone, since a report that arrives later for a dismissed task is refused. A task already dismissed is refused. This tool cannot create, re-send or change a task. Off unless the server was started with --allow-writes."
    )]
    async fn dismiss_task(&self, Parameters(p): Parameters<TaskParams>) -> Result<CallToolResult, McpError> {
        let route = format!("/projects/{}/tasks/{}/dismiss", urlencode(&p.project_id), urlencode(&p.task_id));
        self.forward_write("dismiss_task", &p.project_id, reqwest::Method::POST, route, None)
            .await
    }

    /// Delete an assignment -- `DELETE /projects/{project}/assignments/{assignment}`.
    #[tool(
        description = "Remove one room's blueprint assignment (the id list_assignments gives). The room's own overrides and additions go with it. Nothing in Revit is changed. Off unless the server was started with --allow-writes."
    )]
    async fn delete_assignment(
        &self,
        Parameters(p): Parameters<WriteAssignmentParams>,
    ) -> Result<CallToolResult, McpError> {
        let route = format!("/projects/{}/assignments/{}", urlencode(&p.project_id), urlencode(&p.assignment));
        self.forward_write("delete_assignment", &p.project_id, reqwest::Method::DELETE, route, None)
            .await
    }

    /// Settle a deviation -- `POST /projects/{project}/assignments/{assignment}/deviation`.
    #[tool(
        description = "Settle ONE deviation of an assigned room, for that room only: `keep` an item that moved where it now stands, `leave_out` an item the room no longer holds, or `undo` what the room did to it. Writes the room's item overrides; the blueprint and Revit are untouched. Find the item with audit_assignment. Off unless the server was started with --allow-writes."
    )]
    async fn settle_assignment_deviation(
        &self,
        Parameters(p): Parameters<SettleDeviationParams>,
    ) -> Result<CallToolResult, McpError> {
        let route = format!(
            "/projects/{}/assignments/{}/deviation",
            urlencode(&p.project_id),
            urlencode(&p.assignment)
        );
        let body = serde_json::json!({ "action": p.action, "item_id": p.item_id });
        self.forward_write("settle_assignment_deviation", &p.project_id, reqwest::Method::POST, route, Some(body))
            .await
    }

    /// Update a blueprint -- `PUT /projects/{project}/blueprints/{blueprint}`.
    #[tool(
        description = "Rename a blueprint, choose which revision new assignments use, or mark it in use or not in use. `base` must be the `taken_at` you read (get_blueprint). A blueprint is never deleted and is made only by the Revit push, so there is no tool for either. Off unless the server was started with --allow-writes."
    )]
    async fn update_blueprint(
        &self,
        Parameters(p): Parameters<UpdateBlueprintParams>,
    ) -> Result<CallToolResult, McpError> {
        let route = format!("/projects/{}/blueprints/{}", urlencode(&p.project_id), urlencode(&p.blueprint));
        let body = serde_json::json!({
            "base": p.base, "name": p.name, "current_revision": p.current_revision, "in_use": p.in_use
        });
        self.forward_write("update_blueprint", &p.project_id, reqwest::Method::PUT, route, Some(body))
            .await
    }

    /// Add a revision -- `POST /projects/{project}/blueprints/{blueprint}/revisions`.
    #[tool(
        description = "Add a new REVISION to a blueprint: an edit is always a new revision, never a change to an old one (history is append-only). `revision` carries `base` (the blueprint's `taken_at` as you read it), the content (`outline` and `items`, as get_blueprint shows a revision) and optionally `note` and `make_current` (default true: new assignments use it). Use diff_blueprint and impact_blueprint first to see what it changes in each assigned room. Off unless the server was started with --allow-writes."
    )]
    async fn add_blueprint_revision(
        &self,
        Parameters(p): Parameters<AddRevisionParams>,
    ) -> Result<CallToolResult, McpError> {
        let route = format!("/projects/{}/blueprints/{}/revisions", urlencode(&p.project_id), urlencode(&p.blueprint));
        self.forward_write("add_blueprint_revision", &p.project_id, reqwest::Method::POST, route, Some(p.revision))
            .await
    }

    /// Accept a pending revision -- `POST /projects/{project}/blueprints/{blueprint}/pending/{pending}/accept`.
    #[tool(
        description = "ACCEPT a revision pushed from Revit that is waiting for a person: it becomes the blueprint's next revision and the current one. This is the person's decision about Revit's data, so call it only when the user has said to accept that revision, after showing them diff_blueprint. `item` is the blueprint id; `base` the `taken_at` you read. Off unless the server was started with --allow-writes."
    )]
    async fn accept_pending_revision(
        &self,
        Parameters(p): Parameters<DecidePendingParams>,
    ) -> Result<CallToolResult, McpError> {
        let route = format!(
            "/projects/{}/blueprints/{}/pending/{}/accept",
            urlencode(&p.project_id),
            urlencode(&p.item),
            p.pending
        );
        self.forward_write(
            "accept_pending_revision",
            &p.project_id,
            reqwest::Method::POST,
            route,
            Some(serde_json::json!({ "base": p.base })),
        )
        .await
    }

    /// Reject a pending revision -- `.../pending/{pending}/reject`.
    #[tool(
        description = "REJECT a revision pushed from Revit that is waiting for a person: it moves to `rejected` (kept, never part of the history). Call it only when the user has said to reject it. `item` is the blueprint id. Off unless the server was started with --allow-writes."
    )]
    async fn reject_pending_revision(
        &self,
        Parameters(p): Parameters<DecidePendingParams>,
    ) -> Result<CallToolResult, McpError> {
        let route = format!(
            "/projects/{}/blueprints/{}/pending/{}/reject",
            urlencode(&p.project_id),
            urlencode(&p.item),
            p.pending
        );
        self.forward_write(
            "reject_pending_revision",
            &p.project_id,
            reqwest::Method::POST,
            route,
            Some(serde_json::json!({ "base": p.base })),
        )
        .await
    }

    /// Import tag rules -- `POST /projects/{project}/tagrules/import`.
    #[tool(
        description = "Import tag rules (where a tag sits relative to the element it tags) into the project as generic rules, as the sheet library page's Import does. The answer says how many rules and samples were taken in and how many rules the project's settings will not use. The Revit extractor's observations are not written here. Off unless the server was started with --allow-writes."
    )]
    async fn import_tag_rules(
        &self,
        Parameters(p): Parameters<ImportTagRulesParams>,
    ) -> Result<CallToolResult, McpError> {
        let route = format!("/projects/{}/tagrules/import", urlencode(&p.project_id));
        self.forward_write(
            "import_tag_rules",
            &p.project_id,
            reqwest::Method::POST,
            route,
            Some(serde_json::json!({ "rules": p.rules })),
        )
        .await
    }

    /// Delete a tag rule -- `DELETE /projects/{project}/tagrules/{rule}`.
    #[tool(
        description = "Delete one tag rule (the id list_tag_rules gives). A later Revit push may observe and recreate it. Off unless the server was started with --allow-writes."
    )]
    async fn delete_tag_rule(&self, Parameters(p): Parameters<WriteTagRuleParams>) -> Result<CallToolResult, McpError> {
        let route = format!("/projects/{}/tagrules/{}", urlencode(&p.project_id), urlencode(&p.rule));
        self.forward_write("delete_tag_rule", &p.project_id, reqwest::Method::DELETE, route, None)
            .await
    }

    /// Delete a library sheet -- `DELETE /projects/{project}/sheets/{sheet}?base=`.
    #[tool(
        description = "Delete one sheet from the project's sheet library (the id list_sheets gives). `base` must be the sheet's `taken_at` as you read it (get_sheet); a sheet changed since is refused. Nothing in Revit is changed; the sheet can be pushed again. Off unless the server was started with --allow-writes."
    )]
    async fn delete_sheet(&self, Parameters(p): Parameters<DeleteSheetParams>) -> Result<CallToolResult, McpError> {
        let route = format!(
            "/projects/{}/sheets/{}?base={}",
            urlencode(&p.project_id),
            urlencode(&p.sheet),
            urlencode(&p.base)
        );
        self.forward_write("delete_sheet", &p.project_id, reqwest::Method::DELETE, route, None)
            .await
    }

    /// Accept a pending sheet push -- `.../sheets/{sheet}/pending/{pending}/accept`.
    #[tool(
        description = "ACCEPT a sheet pushed from Revit that changes a library sheet and is waiting for a person (get_sheet lists `pending`). Call it only when the user has said to. `item` is the sheet id. Off unless the server was started with --allow-writes."
    )]
    async fn accept_sheet_push(
        &self,
        Parameters(p): Parameters<DecidePendingParams>,
    ) -> Result<CallToolResult, McpError> {
        let route = format!(
            "/projects/{}/sheets/{}/pending/{}/accept",
            urlencode(&p.project_id),
            urlencode(&p.item),
            p.pending
        );
        self.forward_write(
            "accept_sheet_push",
            &p.project_id,
            reqwest::Method::POST,
            route,
            Some(serde_json::json!({ "base": p.base })),
        )
        .await
    }

    /// Reject a pending sheet push -- `.../sheets/{sheet}/pending/{pending}/reject`.
    #[tool(
        description = "REJECT a pending sheet push from Revit (kept, marked rejected). Call it only when the user has said to. `item` is the sheet id. Off unless the server was started with --allow-writes."
    )]
    async fn reject_sheet_push(
        &self,
        Parameters(p): Parameters<DecidePendingParams>,
    ) -> Result<CallToolResult, McpError> {
        let route = format!(
            "/projects/{}/sheets/{}/pending/{}/reject",
            urlencode(&p.project_id),
            urlencode(&p.item),
            p.pending
        );
        self.forward_write(
            "reject_sheet_push",
            &p.project_id,
            reqwest::Method::POST,
            route,
            Some(serde_json::json!({ "base": p.base })),
        )
        .await
    }

    // -- Project policy (tier 3) ------------------------------------------------------------------------------

    /// Update project settings -- `PUT /api/settings/projects/{project}`.
    #[tool(
        description = "Change a project's settings (hover, tags, appearance, colour plans, areas, hierarchy, milestones and pins, room label, reference sources, ...). Send only the TOP-LEVEL sections to change, each WHOLE as get_project_settings returns it: a section sent replaces the stored one entirely (a half-section would drop the rest of it), a section left out is kept. A key the settings do not have, at the top level or inside a section, is refused with its name and nothing is saved (so a misspelling cannot look applied); `project_id` is taken from the call, never from `settings`. The change goes through the same validation as server start-up and is refused with the reason if the result would not load; before it is written the previous file is backed up, and the new settings apply at once to the running server. THIS process reads settings once at start, so its own tools see the old ones until it is restarted. Policy, not data: call it only for a change the user asked for, and say which sections you changed. Off unless the server was started with --allow-writes."
    )]
    async fn update_project_settings(
        &self,
        Parameters(p): Parameters<UpdateSettingsParams>,
    ) -> Result<CallToolResult, McpError> {
        let route = format!("/api/settings/projects/{}", urlencode(&p.project_id));
        if !p.settings.is_object() {
            return Err(McpError::invalid_params("`settings` must be a JSON object of top-level sections", None));
        }
        let mut body = p.settings;
        body["project_id"] = serde_json::Value::String(p.project_id.clone());
        self.forward_write("update_project_settings", &p.project_id, reqwest::Method::PUT, route, Some(body))
            .await
    }

    /// Create a project -- `POST /api/settings/projects`.
    #[tool(
        description = "Create a new project from a whole settings document (its `project_id` becomes the file name and may not clash with an existing project). Validated like server start-up and refused with the reason when it would not load. Off unless the server was started with --allow-writes."
    )]
    async fn create_project(&self, Parameters(p): Parameters<CreateProjectParams>) -> Result<CallToolResult, McpError> {
        let project = p.settings.get("project_id").and_then(|v| v.as_str()).unwrap_or("").to_string();
        self.forward_write(
            "create_project",
            &project,
            reqwest::Method::POST,
            "/api/settings/projects".to_string(),
            Some(p.settings),
        )
        .await
    }

    /// Activate a pending push -- `POST /projects/{project}/models/{model}/snapshots/pending/activate`.
    #[tool(
        description = "ACTIVATE the pending push of one model: the push Revit sent that the server held back because it would change the model's phase. This is the only route that can change a model's phase, and it replaces what the model currently shows, so call it only when the user has said to, after reading get_pending_snapshot. Off unless the server was started with --allow-writes."
    )]
    async fn activate_pending_snapshot(
        &self,
        Parameters(p): Parameters<ActivatePendingParams>,
    ) -> Result<CallToolResult, McpError> {
        let route = format!(
            "/projects/{}/models/{}/snapshots/pending/activate",
            urlencode(&p.project_id),
            urlencode(&p.model_id)
        );
        self.forward_write("activate_pending_snapshot", &p.project_id, reqwest::Method::POST, route, None)
            .await
    }
}
