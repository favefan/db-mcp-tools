use crate::{diagnostics, request, Desktop, Profile};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};
use tauri::{Manager, State};
use tauri_plugin_notification::{Action, ActionType, NotificationExt};

const SQL_APPROVAL: &str = "sql-approval";
const REGISTRATION_APPROVAL: &str = "registration-approval";
const OPEN_APPROVALS: &str = "open-approvals";

pub fn enable_approval_actions(app: &tauri::AppHandle) -> tauri_plugin_notification::Result<()> {
    let open = Action::builder(OPEN_APPROVALS, "打开应用").build();
    let approve = Action::builder("approve", "批准一次").build();
    let deny = Action::builder("deny", "拒绝").build();
    let registration_actions = vec![open.clone(), deny.clone()];
    // On macOS, opening the native options menu can report the first action.
    let sql_actions = if cfg!(target_os = "macos") {
        vec![open.clone(), approve, deny]
    } else {
        vec![approve, deny]
    };
    app.notification().register_action_types(vec![
        ActionType::builder(SQL_APPROVAL)
            .actions(sql_actions)
            .build(),
        ActionType::builder(REGISTRATION_APPROVAL)
            .actions(registration_actions)
            .build(),
    ])?;
    let handle = app.clone();
    app.notification().on_action(move |event| {
        let Some(notification) = event.notification() else {
            return;
        };
        let Some(kind @ (SQL_APPROVAL | REGISTRATION_APPROVAL)) = notification.action_type_id()
        else {
            return;
        };
        let extra = notification.extra();
        let (Some(profile_id), Some(generation)) = (
            extra.get("profile_id").and_then(Value::as_str),
            extra.get("generation").and_then(Value::as_u64),
        ) else {
            return;
        };
        let stamp = crate::profiles::Stamp {
            profile_id: profile_id.into(),
            generation,
        };
        match event.action_id() {
            "tap" | OPEN_APPROVALS if handle.get_webview_window("main").is_none() => {
                let app = handle.clone();
                let _ = handle.run_on_main_thread(move || {
                    if crate::profiles::matches(&app.state::<Desktop>(), &stamp) {
                        let result = crate::windows::show_main(&app);
                        diagnostics::result("notification.approval_opened", &result);
                    }
                });
            }
            decision @ ("approve" | "deny") if kind == SQL_APPROVAL || decision == "deny" => {
                let Some(id) = extra.get("request_id").and_then(Value::as_str).filter(|id| valid_id(id)) else {
                    return;
                };
                let app = handle.clone();
                let id = id.to_owned();
                let decision = decision.to_owned();
                let registration = kind == REGISTRATION_APPROVAL;
                tauri::async_runtime::spawn(async move {
                    let state = app.state::<Desktop>();
                    let result =
                        decide_approval(&state, &stamp, &id, registration, &decision).await;
                    diagnostics::event(
                        "notification.approval_decision",
                        serde_json::json!({"request_id":id,"decision":decision,"succeeded":result.is_ok()}),
                    );
                    let _ = app
                        .notification()
                        .builder()
                        .title("DB MCP Tools · 审批结果")
                        .body(match result {
                            Ok(()) if decision == "approve" =>
                                "已批准本次请求，等待 Agent 恢复执行。",
                            Ok(()) if registration => "已拒绝本次注册请求。",
                            Ok(()) => "已拒绝本次请求。",
                            Err(_) => "未能确认审批结果，请在待审批页面查看请求状态。",
                        })
                        .extra("destination", "approvals")
                        .extra("profile_id", &stamp.profile_id)
                        .extra("generation", stamp.generation)
                        .show();
                });
            }
            _ => {}
        }
    })
}

async fn decide_approval(
    state: &Desktop,
    stamp: &crate::profiles::Stamp,
    id: &str,
    registration: bool,
    decision: &str,
) -> Result<(), String> {
    let _permit = crate::profiles::operation(state, stamp, "处理系统通知中的审批")?;
    let (profile, token) = {
        let session = state.session.lock().map_err(|err| err.to_string())?;
        if !session.connected {
            return Err("当前配置尚未连接".into());
        }
        (
            session.profile.clone().ok_or("未选择配置")?,
            session.token.clone().ok_or("管理员凭据不可用")?,
        )
    };
    let resource = if registration {
        "registrations"
    } else {
        "approvals"
    };
    request(
        state,
        &profile,
        &token,
        "POST",
        &format!("/admin/v1/{resource}/{id}/{decision}"),
        None,
    )
    .await?;
    Ok(())
}

fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit())
}

#[derive(Default)]
pub struct NotificationState {
    pub enabled: bool,
    seen: HashSet<String>,
    failures: HashMap<String, Instant>,
    reported_requests: VecDeque<String>,
}
impl NotificationState {
    fn reserve_failure(&mut self, instance: &str, now: Instant) -> bool {
        self.failures
            .retain(|_, time| now.duration_since(*time) < Duration::from_secs(60));
        if self.failures.contains_key(instance) {
            return false;
        }
        self.failures.insert(instance.into(), now);
        true
    }

    fn update(&mut self, pending: Vec<PendingApproval>) -> Vec<PendingApproval> {
        let mut seen = HashSet::new();
        let added = pending
            .into_iter()
            .filter(|notice| {
                seen.insert(notice.id.clone()) && self.enabled && !self.seen.contains(&notice.id)
            })
            .collect();
        self.seen = seen;
        added
    }

    fn already_reported(&self, request: &str) -> bool {
        self.reported_requests.iter().any(|id| id == request)
    }

    fn record_reported(&mut self, request: String) {
        const RECENT_REQUESTS: usize = 256;
        if self.reported_requests.len() == RECENT_REQUESTS {
            self.reported_requests.pop_front();
        }
        self.reported_requests.push_back(request);
    }
}

#[derive(Deserialize)]
pub struct PendingApproval {
    id: String,
    #[serde(default)]
    registration: bool,
    #[serde(default)]
    database: String,
    #[serde(default)]
    operation: String,
    #[serde(default)]
    agent_reason: String,
}

fn show_pending(
    app: &tauri::AppHandle,
    stamp: &crate::profiles::Stamp,
    pending: Vec<PendingApproval>,
    lightweight: bool,
) -> Result<(), String> {
    let state = app.state::<Desktop>();
    if !crate::profiles::matches(&state, stamp) {
        return Ok(());
    }
    let notices = state
        .notifications
        .lock()
        .map_err(|e| e.to_string())?
        .update(pending);
    for notice in notices {
        let (title, action_type, body) = if notice.registration {
            (
                "DB MCP Tools · 实体注册待审批",
                REGISTRATION_APPROVAL,
                "打开应用选择连接和权限。".into(),
            )
        } else {
            let operation = notice.operation.to_ascii_uppercase();
            let body = if notice.agent_reason.is_empty() {
                format!("{} · {operation}", notice.database)
            } else {
                format!(
                    "{} · {operation}\n请求说明（Agent 提供）：{}",
                    notice.database, notice.agent_reason
                )
            };
            ("DB MCP Tools · 操作待审批", SQL_APPROVAL, body)
        };
        let result = app
            .notification()
            .builder()
            .title(title)
            .body(body)
            .action_type_id(action_type)
            .extra("destination", "approvals")
            .extra("request_id", &notice.id)
            .extra("profile_id", &stamp.profile_id)
            .extra("generation", stamp.generation)
            .show();
        diagnostics::event(
            "notification.sent",
            serde_json::json!({"succeeded":result.is_ok(),"lightweight":lightweight}),
        );
    }
    Ok(())
}

#[derive(Deserialize)]
struct DatabaseFailure {
    instance_id: String,
    instance_name: String,
    database: String,
    phase: String,
    request_id: String,
    #[serde(default)]
    agent_reason: String,
}

#[derive(Deserialize)]
struct UnapprovedRequest {
    request_id: String,
    #[serde(default)]
    entity_name: String,
    instance_name: String,
    database: String,
    operation: String,
    status: String,
    #[serde(default)]
    agent_reason: String,
}

fn append_agent_reason(body: &mut String, reason: &str) {
    if !reason.is_empty() {
        body.push_str("\n请求说明（Agent 提供）：");
        body.push_str(reason);
    }
}

pub fn handle_event(
    app: &tauri::AppHandle,
    stamp: &crate::profiles::Stamp,
    name: &str,
    event: &str,
) {
    let Some(data) = event.lines().find_map(|line| line.strip_prefix("data: ")) else {
        return;
    };
    match name {
        "database-failed" => {
            if let Ok(failure) = serde_json::from_str(data) {
                database_failed(app, stamp, failure);
            }
        }
        "unapproved-request-completed" => {
            if let Ok(request) = serde_json::from_str(data) {
                unapproved_request_completed(app, stamp, request);
            }
        }
        _ => {}
    }
}

fn notify_logs(
    app: &tauri::AppHandle,
    stamp: &crate::profiles::Stamp,
    request_id: &str,
    title: &str,
    body: String,
    diagnostic: &str,
) -> bool {
    let visible = app
        .get_webview_window("main")
        .is_some_and(|window| window.is_visible().unwrap_or(false));
    let result = app
        .notification()
        .builder()
        .title(title)
        .body(body)
        .extra("destination", "logs")
        .extra("profile_id", &stamp.profile_id)
        .extra("generation", stamp.generation)
        .show();
    diagnostics::event(
        diagnostic,
        serde_json::json!({"request_id":request_id,"succeeded":result.is_ok(),"foreground":visible}),
    );
    result.is_ok()
}

fn database_failed(
    app: &tauri::AppHandle,
    stamp: &crate::profiles::Stamp,
    failure: DatabaseFailure,
) {
    let handle = app.clone();
    let stamp = stamp.clone();
    let _ = app.run_on_main_thread(move || {
        let state = handle.state::<Desktop>();
        if !crate::profiles::matches(&state, &stamp) {
            return;
        }
        let Ok(mut notifications) = state.notifications.lock() else {
            return;
        };
        if notifications.already_reported(&failure.request_id)
            || !notifications.reserve_failure(&failure.instance_id, Instant::now())
        {
            return;
        }
        let stage = match failure.phase.as_str() {
            "preparation" => "连接或元数据预检查失败，尚未进入人工审批，SQL 未执行。",
            "recheck" => "执行前复查失败，SQL 未执行。该请求已失败，请恢复连接后重新提交。",
            _ => "数据库执行阶段失败，请在访问日志中检查请求结果。",
        };
        let mut body = format!("{} · {}\n{stage}", failure.instance_name, failure.database);
        if !failure.agent_reason.is_empty()
            && state
                .preferences
                .lock()
                .is_ok_and(|p| p.unapproved_request_notifications)
        {
            append_agent_reason(&mut body, &failure.agent_reason);
            body.push('\n');
        } else {
            body.push(' ');
        }
        body.push_str("详细信息请打开访问日志。");
        let sent = notify_logs(
            &handle,
            &stamp,
            &failure.request_id,
            "DB MCP Tools · 数据库连接失败",
            body,
            "notification.database_failed",
        );
        if sent && failure.phase == "execution" {
            notifications.record_reported(failure.request_id);
        }
    });
}

fn unapproved_request_completed(
    app: &tauri::AppHandle,
    stamp: &crate::profiles::Stamp,
    request: UnapprovedRequest,
) {
    let title = match request.status.as_str() {
        "succeeded" => "DB MCP Tools · 免审批请求已完成",
        "failed" => "DB MCP Tools · 免审批请求失败",
        "result_unknown" => "DB MCP Tools · 免审批请求结果待确认",
        _ => return,
    };
    let handle = app.clone();
    let stamp = stamp.clone();
    let _ = app.run_on_main_thread(move || {
        let state = handle.state::<Desktop>();
        if !crate::profiles::matches(&state, &stamp)
            || !state
                .preferences
                .lock()
                .is_ok_and(|p| p.unapproved_request_notifications)
        {
            return;
        }
        let Ok(mut notifications) = state.notifications.lock() else {
            return;
        };
        if notifications.already_reported(&request.request_id) {
            return;
        }
        let mut body = format!(
            "{} · {} · {}",
            request.instance_name,
            request.database,
            request.operation.to_ascii_uppercase()
        );
        if !request.entity_name.is_empty() {
            body = format!("{} · {body}", request.entity_name);
        }
        append_agent_reason(&mut body, &request.agent_reason);
        body.push_str("\n详细信息请打开访问日志。");
        if notify_logs(
            &handle,
            &stamp,
            &request.request_id,
            title,
            body,
            "notification.unapproved_request_completed",
        ) {
            notifications.record_reported(request.request_id);
        }
    });
}

#[tauri::command]
pub fn sync_notifications(
    app: tauri::AppHandle,
    state: State<'_, Desktop>,
    pending: Vec<PendingApproval>,
    session: crate::profiles::Stamp,
) -> Result<(), String> {
    let _guard = crate::profiles::operation(&state, &session, "同步审批通知")?;
    if pending.len() > 1000 || pending.iter().any(|notice| !valid_id(&notice.id)) {
        return Err("通知请求标识无效".into());
    }
    show_pending(&app, &session, pending, false)
}

pub async fn changed(
    app: &tauri::AppHandle,
    profile: &Profile,
    token: &str,
    stamp: &crate::profiles::Stamp,
) {
    if app.get_webview_window("main").is_some() {
        return;
    }
    let state = app.state::<Desktop>();
    if !state.notifications.lock().is_ok_and(|n| n.enabled) {
        return;
    }
    let mut pending = Vec::new();
    for (path, registration) in [
        ("/admin/v1/approvals", false),
        ("/admin/v1/registrations", true),
    ] {
        let response = request(&state, profile, token, "GET", path, None).await;
        let values = match response {
            Ok(Value::Array(values)) => values,
            _ => {
                diagnostics::event(
                    "notification.collection_failed",
                    serde_json::json!({"route":path}),
                );
                return;
            }
        };
        for value in values {
            if value["status"] != "pending" {
                continue;
            }
            let Ok(mut notice) = serde_json::from_value::<PendingApproval>(value) else {
                continue;
            };
            if valid_id(&notice.id) {
                notice.registration = registration;
                pending.push(notice);
            }
        }
    }
    if app.get_webview_window("main").is_some() {
        return;
    }
    let _ = show_pending(app, stamp, pending, true);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn database_failure_toasts_coalesce_per_instance() {
        let mut state = NotificationState::default();
        let now = Instant::now();
        assert!(!state.enabled);
        assert!(state.reserve_failure("one", now));
        assert!(!state.reserve_failure("one", now + Duration::from_secs(59)));
        assert!(state.reserve_failure("one", now + Duration::from_secs(62)));
        assert!(!state.reserve_failure("one", now + Duration::from_secs(63)));
        assert!(state.reserve_failure("two", now + Duration::from_secs(63)));
    }
    #[test]
    fn recent_request_notifications_share_a_bounded_history() {
        let mut state = NotificationState::default();
        state.record_reported("first".into());
        assert!(state.already_reported("first"));
        assert!(!state.already_reported("second"));
        for request in 0..256 {
            state.record_reported(request.to_string());
        }
        assert!(!state.already_reported("first"));
        assert!(state.already_reported("255"));
    }

    #[test]
    fn frontend_handoff_and_background_events_do_not_repeat_old_requests() {
        let pending = |ids: &[&str]| -> Vec<PendingApproval> {
            ids.iter()
                .map(|id| serde_json::from_value(serde_json::json!({"id": id})).unwrap())
                .collect()
        };
        let mut state = NotificationState {
            enabled: true,
            ..NotificationState::default()
        };
        assert_eq!(state.update(pending(&["known"])).len(), 1);
        assert_eq!(state.update(pending(&["known", "new"])).len(), 1);
        assert!(state.update(pending(&["known", "new"])).is_empty());
        state.enabled = false;
        assert!(state.update(pending(&["later"])).is_empty());
        state.enabled = true;
        assert!(state.update(pending(&["later"])).is_empty());
    }
}
