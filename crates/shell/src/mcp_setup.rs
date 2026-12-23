use gpui_kit::component::{WindowExt as _, notification::Notification};
use gpui_kit::{Context, Window};

use super::AppShell;

impl AppShell {
    pub(super) fn setup_mcp(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mcp_setup_task.is_some() {
            window.push_notification(Notification::info("Setup is already running."), cx);
            return;
        }
        window.push_notification(Notification::info("Connecting Castle to your AI apps…"), cx);
        let agent_access = self.agent_access.clone();
        let setup = cx
            .background_executor()
            .spawn(async move { agent_access.setup_mcp() });
        self.mcp_setup_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = setup.await;
            this.update_in(cx, |this, window, cx| {
                this.mcp_setup_task = None;
                match result {
                    Ok(_) => window.push_notification(
                        Notification::success(
                            "Setup complete. Restart Codex or OpenCode to apply changes.",
                        ),
                        cx,
                    ),
                    Err(message) => window.push_notification(Notification::error(message), cx),
                }
                this.settings_view
                    .update(cx, |settings, cx| settings.refresh_agent_access(cx));
            })
            .ok();
        }));
    }
}
