//! GTK4 layer: application, stylesheets, window, dialogs.

pub mod dialogs;
mod dragview;
pub mod settings;
pub mod window;

#[cfg(feature = "layer-shell")]
pub mod layer_shell;

use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

use crate::config::{self, Config};
use crate::theme;
use window::Organizer;

pub const HAVE_LAYER_SHELL: bool = cfg!(feature = "layer-shell");

pub struct AppCtx {
    pub applet: bool,
    pub start: std::time::Instant,
    theme_provider: gtk::CssProvider,
    hold: RefCell<Option<gio::ApplicationHoldGuard>>,
    idle_source: RefCell<Option<glib::SourceId>>,
}

impl AppCtx {
    pub fn apply_look(&self, cfg: &Config) {
        let mut look = cfg.look();
        // Dark GTK theme: the "system" theme takes its light reds from it.
        look.system_dark = pop_tools_ui::system_prefers_dark();
        self.theme_provider
            .load_from_string(&theme::app_css(&cfg.theme, &look));
    }

    fn cancel_idle_quit(&self) {
        if let Some(id) = self.idle_source.borrow_mut().take() {
            id.remove();
        }
    }

    /// Quits if the window is not reopened before the delay chosen in
    /// the Resource Optimizer (`idle_quit_minutes`). The process stays
    /// resident so reopening is instant; past that delay it is
    /// better to give the memory back.
    fn schedule_idle_quit(self: &Rc<Self>, app: &gtk::Application) {
        self.cancel_idle_quit();
        let minutes = config::idle_quit_minutes();
        if minutes == 0 {
            return;
        }
        let ctx = Rc::downgrade(self);
        let app = app.clone();
        let id = glib::timeout_add_seconds_local_once(minutes * 60, move || {
            let Some(ctx) = ctx.upgrade() else { return };
            *ctx.idle_source.borrow_mut() = None;
            if !app.windows().is_empty() {
                return; // reopened in the meantime: do nothing
            }
            if dialogs::jobs_active() {
                // An update or uninstall is still running: do not
                // interrupt it, retry later.
                ctx.schedule_idle_quit(&app);
                return;
            }
            ctx.hold.borrow_mut().take();
            app.quit();
        });
        *self.idle_source.borrow_mut() = Some(id);
    }
}

pub const APP_ID: &str = "com.github.cosmicapporganizer.rs";

pub fn run(start: std::time::Instant) -> glib::ExitCode {
    // Software renderer (Cairo), like the menu: for a static icon grid
    // it avoids the GL/Vulkan context (RSS ~65 MB vs ~170 MB, first
    // render ~115 ms vs ~315 ms, measured).
    // A value already set by the user (`GSK_RENDERER=…`) is
    // respected. Before any thread: safe. Grid-specific setting:
    // `maybe_launch` and `restart` remove it from the environment of
    // launched applications.
    crate::menu::exec::init_child_env();
    crate::menu::exec::set_menu_var("GSK_RENDERER", "cairo");
    let applet = std::env::var("ORGANIZER_APPLET").as_deref() == Ok("1");
    // Distinct id in applet mode: keeps the top bar button from merely
    // raising an already-open normal window.
    let app_id = if applet {
        format!("{APP_ID}.Applet")
    } else {
        APP_ID.to_string()
    };
    let app = gtk::Application::builder().application_id(app_id).build();

    // `gtk::Application` only initializes GTK in `run()`, but `AppCtx` creates its
    // `CssProvider` right away (and `CssProvider::new()` requires an initialized
    // GTK). So init is forced here: it is idempotent, and
    // `Application::run()` reuses it.
    if let Err(e) = gtk::init() {
        eprintln!("GTK: initialization failed ({e}).");
        return glib::ExitCode::FAILURE;
    }

    let ctx = Rc::new(AppCtx {
        applet,
        start,
        theme_provider: gtk::CssProvider::new(),
        hold: RefCell::new(None),
        idle_source: RefCell::new(None),
    });

    let startup_ctx = ctx.clone();
    app.connect_startup(move |_| {
        config::ensure_user_files();
        let cfg = Config::load();

        // A blinking cursor redraws the whole window twice per
        // second: with Cairo that is ~30 % of a core while search has
        // focus (measured), vs ~0 % without blinking. Same setting as the menu.
        if let Some(settings) = gtk::Settings::default() {
            settings.set_gtk_cursor_blink(false);
        }

        let Some(display) = gtk::gdk::Display::default() else {
            return;
        };

        let base = gtk::CssProvider::new();
        base.load_from_string(theme::BASE_CSS);
        gtk::style_context_add_provider_for_display(
            &display,
            &base,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );

        gtk::style_context_add_provider_for_display(
            &display,
            &startup_ctx.theme_provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        startup_ctx.apply_look(&cfg);

        let style = config::style_file();
        if style.exists() {
            let user = gtk::CssProvider::new();
            user.load_from_path(&style);
            gtk::style_context_add_provider_for_display(
                &display,
                &user,
                gtk::STYLE_PROVIDER_PRIORITY_USER,
            );
        }
    });

    let activate_ctx = ctx.clone();
    app.connect_activate(move |app| {
        // An already hidden window (deferred destruction, see `dismiss`) counts
        // as closed: the next press opens a fresh one.
        let shown = app.windows().into_iter().find(|w| w.is_visible());
        if activate_ctx.applet {
            if shown.is_some() {
                window::dismiss_all();
                return;
            }
            activate_ctx.cancel_idle_quit();
            if activate_ctx.hold.borrow().is_none() {
                *activate_ctx.hold.borrow_mut() = Some(app.hold());
            }
            Organizer::new(app, activate_ctx.clone()).window.present();
            return;
        }
        match shown {
            Some(w) => w.present(),
            None => Organizer::new(app, activate_ctx.clone()).window.present(),
        }
    });

    // `run_with_args` with an empty list: GTK must not try to parse
    // our subcommands (`panel`, `shortcut`, `update`), already handled in
    // `main()`.
    app.run_with_args::<&str>(&[])
}
