//! Project-scoped task operations and local chat commands.
use super::*;

fn validate_due_time(raw: &str) -> Res<()> {
    if raw.is_empty() {
        return Ok(());
    }
    let parts: Vec<&str> = raw.split(':').collect();
    if parts.len() != 2 {
        return Err("Due time must be in HH:MM format.".into());
    }
    let h: u32 = parts[0].parse().map_err(|_| "Invalid due hour.")?;
    let m: u32 = parts[1].parse().map_err(|_| "Invalid due minute.")?;
    if h >= 24 || m >= 60 {
        return Err("Due time must be between 00:00 and 23:59.".into());
    }
    Ok(())
}

fn next_recurring_date(base: &str, recurrence: &str) -> String {
    let today = chrono::Local::now().date_naive();
    let d = chrono::NaiveDate::parse_from_str(base, "%Y-%m-%d").unwrap_or(today);
    use chrono::Datelike;
    let next = match recurrence {
        "daily" => d.succ_opt().unwrap_or(d),
        "weekdays" => {
            let mut cur = d.succ_opt().unwrap_or(d);
            while matches!(cur.weekday(), chrono::Weekday::Sat | chrono::Weekday::Sun) {
                cur = cur.succ_opt().unwrap_or(cur);
            }
            cur
        }
        "weekly" => d + chrono::Duration::days(7),
        "monthly" => d + chrono::Duration::days(30),
        _ => return String::new(),
    };
    next.format("%Y-%m-%d").to_string()
}

fn has_dep_cycle(tasks: &[Value], start_id: &str, proposed_deps: &[String]) -> bool {
    let map: HashMap<&str, Vec<&str>> = tasks
        .iter()
        .map(|t| {
            let tid = field(t, "id");
            let deps = if tid == start_id {
                proposed_deps.iter().map(String::as_str).collect()
            } else {
                t["dependsOn"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str())
                    .collect()
            };
            (tid, deps)
        })
        .collect();
    let mut stack: Vec<&str> = proposed_deps.iter().map(String::as_str).collect();
    let mut seen = HashSet::new();
    while let Some(cur) = stack.pop() {
        if cur == start_id {
            return true;
        }
        if seen.insert(cur)
            && let Some(nexts) = map.get(cur)
        {
            stack.extend(nexts);
        }
    }
    false
}

fn query_tasks(all: Vec<Value>, args: &Value) -> Vec<Value> {
    let done_map: HashSet<String> = all
        .iter()
        .filter(|t| t["done"] == true || field(t, "status") == "done")
        .map(|t| field(t, "id").to_owned())
        .collect();
    let query = field(args, "query").trim().to_lowercase();
    let status = field(args, "status");
    let tag = field(args, "tag");
    let priority = args["priority"].as_u64();
    let due_before = field(args, "due_before");
    let due_after = field(args, "due_after");
    let include_archived = args["include_archived"] == true;
    let archived_only = args["archived_only"] == true;
    let ready_only = args["ready_only"] == true;
    let sort_by = field(args, "sort_by");
    let limit = args["limit"].as_u64().unwrap_or(50).clamp(1, 200) as usize;
    let offset = args["offset"].as_u64().unwrap_or(0) as usize;

    let mut rows: Vec<Value> = all
        .into_iter()
        .filter_map(|mut t| {
            let is_archived = t["archived"] == true;
            if archived_only && !is_archived {
                return None;
            }
            if !archived_only && !include_archived && is_archived {
                return None;
            }
            let st = if t["done"] == true || field(&t, "status") == "done" {
                "done"
            } else if field(&t, "status") == "doing" {
                "doing"
            } else {
                "todo"
            };
            if !status.is_empty() && st != status {
                return None;
            }
            if !tag.is_empty() && field(&t, "tag") != tag {
                return None;
            }
            if let Some(p) = priority
                && t["priority"].as_u64().unwrap_or(1) != p
            {
                return None;
            }
            let dt = field(&t, "date");
            if !due_before.is_empty() && (dt.is_empty() || dt > due_before) {
                return None;
            }
            if !due_after.is_empty() && (dt.is_empty() || dt < due_after) {
                return None;
            }
            if !query.is_empty() {
                let hay = format!(
                    "{} {} {}",
                    field(&t, "title"),
                    field(&t, "note"),
                    field(&t, "tag")
                )
                .to_lowercase();
                if !hay.contains(&query) {
                    return None;
                }
            }
            let blocked_by: Vec<String> = t["dependsOn"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str())
                .filter(|dep| !done_map.contains(*dep))
                .map(str::to_owned)
                .collect();
            let blocked = !blocked_by.is_empty() && st != "done";
            if ready_only && blocked {
                return None;
            }
            if let Some(obj) = t.as_object_mut() {
                obj.insert("blocked".into(), json!(blocked));
                obj.insert("blockedBy".into(), json!(blocked_by));
            }
            Some(t)
        })
        .collect();

    rows.sort_by(|a, b| match sort_by {
        "priority" => b["priority"]
            .as_u64()
            .unwrap_or(1)
            .cmp(&a["priority"].as_u64().unwrap_or(1)),
        "due" => {
            let da = format!("{} {}", field(a, "date"), field(a, "dueTime"));
            let db = format!("{} {}", field(b, "date"), field(b, "dueTime"));
            let ea = field(a, "date").is_empty();
            let eb = field(b, "date").is_empty();
            ea.cmp(&eb).then(da.cmp(&db))
        }
        "order" => a["order"]
            .as_i64()
            .unwrap_or(999_999)
            .cmp(&b["order"].as_i64().unwrap_or(999_999)),
        "updated" => b["updated"]
            .as_i64()
            .unwrap_or(0)
            .cmp(&a["updated"].as_i64().unwrap_or(0)),
        _ => {
            // Default: execution ordering — unblocked first, explicit order asc,
            // priority desc, due date+time asc, updated desc.
            let ba = a["blocked"] == true;
            let bb = b["blocked"] == true;
            let oa = a["order"].as_i64().unwrap_or(999_999);
            let ob = b["order"].as_i64().unwrap_or(999_999);
            let pa = a["priority"].as_u64().unwrap_or(1);
            let pb = b["priority"].as_u64().unwrap_or(1);
            let da = format!("{} {}", field(a, "date"), field(a, "dueTime"));
            let db = format!("{} {}", field(b, "date"), field(b, "dueTime"));
            let ea = field(a, "date").is_empty();
            let eb = field(b, "date").is_empty();
            ba.cmp(&bb)
                .then(oa.cmp(&ob))
                .then(pb.cmp(&pa))
                .then(ea.cmp(&eb))
                .then(da.cmp(&db))
                .then(
                    b["updated"]
                        .as_i64()
                        .unwrap_or(0)
                        .cmp(&a["updated"].as_i64().unwrap_or(0)),
                )
        }
    });

    rows.into_iter().skip(offset).take(limit).collect()
}

impl Session {
    fn task_kind(&self) -> &'static str {
        if self.project.is_empty() {
            "tasks"
        } else {
            "projectTasks"
        }
    }
    fn tasks(&self) -> Res<Vec<Value>> {
        Ok(self
            .s
            .db
            .list_in(&self.scope, self.task_kind())?
            .into_iter()
            .filter(|t| field(t, "projectId") == self.project)
            .collect())
    }
    pub(super) fn check_task(&self, task_id: &str) -> Res<()> {
        let item = self.s.db.get_in(&self.scope, self.task_kind(), task_id)?;
        if field(&item, "projectId") != self.project {
            return Err("Task not found in this project.".into());
        }
        Ok(())
    }
    pub(super) fn link_task_subagent(
        &self,
        task_id: &str,
        agent_id: &str,
        agent_name: &str,
    ) -> Res<Value> {
        if task_id.is_empty() {
            return Ok(Value::Null);
        }
        self.check_task(task_id)?;
        let kind = self.task_kind();
        let mut item = self.s.db.get_in(&self.scope, kind, task_id)?;
        item["subagent"] = json!({
            "id": agent_id,
            "name": agent_name,
            "status": "running",
            "startedAt": chrono::Utc::now().timestamp_millis(),
        });
        item["subagentRun"] = json!(agent_id);
        item["status"] = json!("doing");
        item["done"] = json!(false);
        let saved = self.s.db.save_in(&self.scope, kind, item)?;
        self.emit(json!({"event": "task", "scope": self.scope, "item": saved}));
        Ok(saved)
    }
    pub(super) fn finish_task_subagent(
        &self,
        task_id: &str,
        agent_id: &str,
        status: &str,
        summary: &str,
        ok: bool,
    ) -> Res<Value> {
        if task_id.is_empty() {
            return Ok(Value::Null);
        }
        self.check_task(task_id)?;
        let kind = self.task_kind();
        let mut item = self.s.db.get_in(&self.scope, kind, task_id)?;
        if field(&item["subagent"], "id") == agent_id {
            item["subagent"]["status"] = json!(status);
            item["subagent"]["finishedAt"] = json!(chrono::Utc::now().timestamp_millis());
            item["subagent"]["summary"] = json!(clip(summary, 500));
        }
        item["subagentResult"] = json!({
            "runId": agent_id,
            "ok": ok,
            "status": status,
            "summary": clip(summary, 800),
        });
        let saved = self.s.db.save_in(&self.scope, kind, item)?;
        self.emit(json!({"event": "task", "scope": self.scope, "item": saved}));
        Ok(saved)
    }
    pub(super) fn task(&self, name: &str, args: &Value) -> Res<Value> {
        if name == "list_tasks" {
            let all = self.tasks()?;
            return Ok(Value::Array(query_tasks(all, args)));
        }
        if name != "add_task"
            && field(
                &self
                    .s
                    .db
                    .get_in(&self.scope, self.task_kind(), field(args, "id"))?,
                "projectId",
            ) != self.project
        {
            return Err("Task not found in this project.".into());
        }
        if name == "delete_task" {
            let tid = field(args, "id").trim();
            if tid.is_empty() {
                return Err("Missing task ID to delete.".into());
            }
            self.s.db.delete_in(&self.scope, self.task_kind(), tid)?;
            self.emit(json!({"event": "task_deleted", "projectId":self.project, "scope": self.scope, "id": tid}));
            return Ok(json!({"deleted": true, "id": tid}));
        }
        let all_tasks = self.tasks()?;
        let mut item = if name == "add_task" {
            json!({
                "title": "", "date": "", "dueTime": "", "recurrence": "",
                "archived": false, "dependsOn": [], "tag": "", "note": "",
                "priority": 1, "done": false, "status": "todo", "subtasks": []
            })
        } else {
            self.s
                .db
                .get_in(&self.scope, self.task_kind(), field(args, "id"))?
        };
        let was_done = item["done"] == true || field(&item, "status") == "done";
        for k in ["title", "note", "tag", "date", "dueTime"] {
            if let Some(v) = args[k].as_str() {
                item[k] = json!(v);
            }
        }
        if let Some(rec) = args["recurrence"].as_str() {
            if !matches!(rec, "" | "daily" | "weekdays" | "weekly" | "monthly") {
                return Err("Invalid recurrence interval.".into());
            }
            item["recurrence"] = json!(rec);
        }
        if args["archived"].is_boolean() {
            item["archived"] = args["archived"].clone();
        }
        if let Some(ord) = args["order"].as_i64() {
            item["order"] = json!(ord);
        }
        if let Some(deps) = args["dependsOn"].as_array() {
            let clean: Vec<String> = deps
                .iter()
                .filter_map(|v| v.as_str().map(str::trim))
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
            let tid = field(&item, "id").to_owned();
            if !tid.is_empty() && has_dep_cycle(&all_tasks, &tid, &clean) {
                return Err("Circular dependency detected between tasks.".into());
            }
            item["dependsOn"] = json!(clean);
        }
        if let Some(status @ ("todo" | "doing" | "done")) = args["status"].as_str() {
            item["status"] = json!(status);
            item["done"] = json!(status == "done");
        } else if args["done"].is_boolean() {
            item["done"] = args["done"].clone();
            item["status"] = json!(if args["done"] == true { "done" } else { "todo" });
        }
        if let Some(list) = args["subtasks"].as_array() {
            if list.len() > 80 {
                return Err("Maximum 80 subtasks".into());
            }
            item["subtasks"] = Value::Array(
                list.iter()
                    .map(|t| json!({"id":id(),"title":clip(field(t,"title"),600),"done":t["done"]==true}))
                    .collect(),
            );
        }
        if let Some(n) = args["priority"].as_u64() {
            item["priority"] = json!(n.min(2));
        }
        if !field(&item, "date").is_empty() {
            chrono::NaiveDate::parse_from_str(field(&item, "date"), "%Y-%m-%d")
                .map_err(|_| "Invalid date")?;
        }
        validate_due_time(field(&item, "dueTime"))?;
        if !self.project.is_empty() {
            item["projectId"] = json!(self.project);
        }
        let saved = self.s.db.save_in(&self.scope, self.task_kind(), item)?;
        self.emit(json!({"event": "task", "scope": self.scope, "item": saved}));

        // Spawn next recurring task instance when transitioning to done
        let now_done = saved["done"] == true;
        let rec = field(&saved, "recurrence");
        if name == "update_task" && !was_done && now_done && !rec.is_empty() {
            let next_date = next_recurring_date(field(&saved, "date"), rec);
            let reset_steps: Vec<Value> = saved["subtasks"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|st| json!({"id": id(), "title": field(st, "title"), "done": false}))
                .collect();
            let next_item = json!({
                "projectId":saved["projectId"],
                "title": field(&saved, "title"),
                "note": field(&saved, "note"),
                "tag": field(&saved, "tag"),
                "date": next_date,
                "dueTime": field(&saved, "dueTime"),
                "recurrence": rec,
                "priority": saved["priority"].as_u64().unwrap_or(1),
                "done": false,
                "status": "todo",
                "archived": false,
                "dependsOn": [],
                "subtasks": reset_steps,
            });
            if let Ok(spawned) = self.s.db.save_in(&self.scope, self.task_kind(), next_item) {
                self.emit(json!({"event": "task", "scope": self.scope, "item": spawned}));
            }
        }
        Ok(saved)
    }
}

pub(super) fn is_todo_command(prompt: &str) -> bool {
    prompt == "/todo" || prompt.starts_with("/todo ") || prompt == "/today"
}

pub(super) fn offline(ctx: &Session, prompt: &str) -> Res<()> {
    let vi = field(&ctx.config, "uiLanguage") == "vi";
    if prompt.trim() == "/todo" {
        return Err(if vi {
            "Nhập tên việc sau /todo, ví dụ: /todo Đọc tài liệu."
        } else {
            "Add a task title after /todo, e.g. /todo Read docs tomorrow."
        }
        .into());
    }
    let today = chrono::Local::now().date_naive();
    let lower = prompt.to_lowercase();
    let reply = if let Some(prefix) = [
        "/todo ",
        "add task ",
        "create task ",
        "remind me ",
        "thêm việc ",
        "tạo việc ",
        "nhắc tôi ",
        "thêm công việc ",
    ]
    .iter()
    .find(|p| lower.starts_with(**p))
    {
        if ctx.mode != 2 || !ctx.tools.contains_key("add_task") {
            return Err(if vi {
                "Chuyển sang Agent và bật công cụ thêm việc."
            } else {
                "Switch to Agent mode and enable the add task tool."
            }
            .into());
        }
        let mut title = prompt[prefix.len()..]
            .trim_start_matches(':')
            .trim()
            .to_string();
        let tomorrow_suffix = [" tomorrow", " ngày mai"]
            .iter()
            .find(|s| lower.ends_with(**s))
            .copied();
        let today_suffix = [" today", " hôm nay"]
            .iter()
            .find(|s| lower.ends_with(**s))
            .copied();
        let tomorrow = tomorrow_suffix.is_some();
        if let Some(suf) = tomorrow_suffix.or(today_suffix) {
            title.truncate(title.len().saturating_sub(suf.len()));
            title = title.trim().to_string();
        }
        let due = if tomorrow {
            today.succ_opt().unwrap_or(today)
        } else {
            today
        };
        let item = ctx.task(
            "add_task",
            &json!({"title": title, "date": due.to_string()}),
        )?;
        if vi {
            format!(
                "Đã thêm **{}** vào danh sách ngày {}.",
                field(&item, "title"),
                due.format("%d/%m")
            )
        } else {
            format!(
                "Added **{}** to your list for {}.",
                field(&item, "title"),
                due.format("%m/%d")
            )
        }
    } else if lower == "/today"
        || lower.contains("today's tasks")
        || lower.contains("task list")
        || lower.contains("hôm nay")
        || lower.contains("danh sách việc")
        || lower.contains("kế hoạch")
    {
        if !ctx.tools.contains_key("list_tasks") {
            return Err(if vi {
                "Bật công cụ đọc việc và chọn Agent hoặc Lập kế hoạch"
            } else {
                "Enable the read tasks tool and select Agent or Plan mode"
            }
            .into());
        }
        let tasks = ctx.tasks()?;
        let date = today.to_string();
        let mut due = tasks
            .iter()
            .filter(|t| {
                t["done"] != true
                    && t["archived"] != true
                    && !field(t, "date").is_empty()
                    && field(t, "date") <= date.as_str()
            })
            .collect::<Vec<_>>();
        due.sort_by_key(|t| std::cmp::Reverse(t["priority"].as_u64()));
        if due.is_empty() {
            if vi {
                "Bạn đã xong việc hôm nay."
            } else {
                "You're all caught up for today."
            }
            .into()
        } else if vi {
            format!(
                "**Việc cần làm** · {}\n\n{}",
                today.format("%d/%m"),
                due.iter()
                    .enumerate()
                    .map(|(i, t)| format!("{}. {}", i + 1, field(t, "title")))
                    .collect::<Vec<_>>()
                    .join("\n")
            )
        } else {
            format!(
                "**Tasks due** · {}\n\n{}",
                today.format("%m/%d"),
                due.iter()
                    .enumerate()
                    .map(|(i, t)| format!("{}. {}", i + 1, field(t, "title")))
                    .collect::<Vec<_>>()
                    .join("\n")
            )
        }
    } else if vi {
        "Bạn đang ở chế độ **lệnh cục bộ**. Dùng `/todo Đọc tài liệu ngày mai` để thêm việc hoặc `/today` để xem việc cần làm.\n\nĐể trò chuyện với AI, hãy kết nối ChatGPT, Ollama hoặc tài khoản API.".into()
    } else {
        "You are in **local command** mode. Use `/todo Read docs tomorrow` to add a task or `/today` to view tasks due.\n\nTo chat with AI, connect ChatGPT, Ollama, or an API account.".into()
    };
    ctx.emit(json!({"event": "text", "text": reply}));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn task_primitives_filter_order_and_cycle_detection() {
        let tasks = vec![
            json!({"id":"t1","title":"Schema","priority":1,"status":"todo","done":false,"date":"2026-12-30","dueTime":"10:00","order":1}),
            json!({"id":"t2","title":"API","priority":2,"status":"todo","done":false,"date":"2026-12-30","dueTime":"09:00","dependsOn":["t1"]}),
            json!({"id":"t3","title":"Old","priority":0,"status":"done","done":true,"archived":true}),
        ];
        assert!(has_dep_cycle(&tasks, "t1", &["t2".into()]));
        assert!(!has_dep_cycle(&tasks, "t2", &["t1".into()]));
        let ready = query_tasks(tasks.clone(), &json!({"ready_only": true}));
        assert_eq!(ready.len(), 1);
        assert_eq!(ready[0]["id"], "t1");
        let exec = query_tasks(tasks.clone(), &json!({"sort_by": "execution"}));
        assert_eq!(exec.len(), 2);
        assert_eq!(exec[0]["id"], "t1");
        assert_eq!(exec[1]["blocked"], true);
        let arch = query_tasks(tasks, &json!({"archived_only": true}));
        assert_eq!(arch.len(), 1);
        assert_eq!(arch[0]["id"], "t3");
        assert!(validate_due_time("14:30").is_ok());
        assert!(validate_due_time("25:00").is_err());
        assert_eq!(next_recurring_date("2026-12-30", "daily"), "2026-12-31");
        assert_eq!(next_recurring_date("2026-12-30", "weekly"), "2027-01-06");
    }
}
