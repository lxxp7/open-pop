//! Dialogs; generic primitives are re-exported from `pop_tools_ui::dialogs`.

pub use pop_tools_ui::dialogs::{
    ask, ask_detached, busy, button_row, close_bound_to, close_on_escape, dialog_window, error,
    info, jobs_active, live_parent, present_existing, prompt, register, run_process, run_steps,
};

pub fn run_update<R: Fn() + 'static>(parent: Option<&gtk::Window>, restart: R) {
    pop_tools_ui::dialogs::run_update(parent, crate::updater::download_and_install, restart);
}
