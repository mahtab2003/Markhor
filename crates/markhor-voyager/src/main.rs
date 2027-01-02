// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-voyager — Voyager, the Safari-equivalent Markhor browser.
//!
//! WebKit2GTK 4.1 + GTK3 through raw FFI (no gtk/webkit crates:
//! they are not vendored for offline builds; build.rs links via
//! pkg-config). Tabs, address/search bar, back/forward/reload/
//! stop, bookmarks, persistent history, downloads, find in page,
//! zoom, reader text size, private tabs/window (ephemeral
//! WebKit context, no history), start page with Favourites tiles,
//! mac-style toolbar. Pure model + tests in model.rs.
//!
//! Packaging note (parent): runtime Depends libwebkit2gtk-4.1-0,
//! libgtk-3-0; build Depends libwebkit2gtk-4.1-dev, libgtk-3-dev.
//! Debian bookworm ships libwebkit2gtk-4.1-0 (2.50.x backport
//! line); every API used here exists since WebKitGTK 2.40.

mod model;

use model::Store;
use std::ffi::{c_char, c_void, CStr, CString};
use std::ptr::null_mut;

type W = *mut c_void;
const NULL: W = null_mut();

#[allow(non_camel_case_types)]
type gboolean = i32;

extern "C" {
    fn gtk_init(argc: *mut i32, argv: *mut *mut *mut c_char);
    fn gtk_main();
    fn gtk_main_quit();
    fn gtk_window_new(kind: i32) -> W;
    fn gtk_window_set_title(win: W, title: *const c_char);
    fn gtk_window_set_default_size(win: W, w: i32, h: i32);
    fn gtk_window_set_transient_for(win: W, parent: W);
    fn gtk_container_add(container: W, widget: W);
    fn gtk_widget_show_all(w: W);
    fn gtk_widget_hide(w: W);
    fn gtk_widget_destroy(w: W);
    fn gtk_widget_set_sensitive(w: W, sensitive: gboolean);
    fn gtk_widget_grab_focus(w: W);
    fn gtk_widget_get_style_context(w: W) -> W;
    fn gtk_style_context_add_class(ctx: W, class: *const c_char);
    fn gtk_box_new(orientation: i32, spacing: i32) -> W;
    fn gtk_box_pack_start(box_: W, child: W, expand: gboolean, fill: gboolean, padding: u32);
    fn gtk_button_new_with_label(label: *const c_char) -> W;
    fn gtk_button_set_label(btn: W, label: *const c_char);
    fn gtk_toggle_button_new_with_label(label: *const c_char) -> W;
    fn gtk_toggle_button_get_active(btn: W) -> gboolean;
    fn gtk_toggle_button_set_active(btn: W, active: gboolean);
    fn gtk_entry_new() -> W;
    fn gtk_entry_set_text(entry: W, text: *const c_char);
    fn gtk_entry_get_text(entry: W) -> *const c_char;
    fn gtk_entry_set_placeholder_text(entry: W, text: *const c_char);
    fn gtk_editable_select_region(editable: W, start: i32, end: i32);
    fn gtk_label_new(text: *const c_char) -> W;
    fn gtk_label_set_text(label: W, text: *const c_char);
    fn gtk_notebook_new() -> W;
    fn gtk_notebook_append_page(nb: W, child: W, tab_label: W) -> i32;
    fn gtk_notebook_get_current_page(nb: W) -> i32;
    fn gtk_notebook_set_current_page(nb: W, page: i32);
    fn gtk_notebook_remove_page(nb: W, page: i32);
    fn gtk_notebook_set_tab_reorderable(nb: W, child: W, reorderable: gboolean);
    fn gtk_scrolled_window_new(hadj: W, vadj: W) -> W;
    fn gtk_list_box_new() -> W;
    fn gtk_list_box_row_new() -> W;
    fn gtk_list_box_row_get_index(row: W) -> i32;
    fn gtk_css_provider_new() -> W;
    fn gtk_css_provider_load_from_data(
        provider: W,
        data: *const c_char,
        len: isize,
        err: *mut W,
    ) -> gboolean;
    fn gtk_style_context_add_provider_for_screen(screen: W, provider: W, priority: u32);
    fn gdk_screen_get_default() -> W;
    fn g_signal_connect_data(
        instance: W,
        signal: *const c_char,
        handler: *const c_void,
        data: *mut c_void,
        destroy: *const c_void,
        flags: i32,
    ) -> u64;
    fn g_timeout_add(interval: u32, func: *const c_void, data: *mut c_void) -> u32;

    fn webkit_web_view_new() -> W;
    fn webkit_web_view_new_with_context(context: W) -> W;
    fn webkit_web_context_new_ephemeral() -> W;
    fn webkit_web_context_get_default() -> W;
    fn webkit_web_view_get_context(view: W) -> W;
    fn webkit_web_view_load_uri(view: W, uri: *const c_char);
    fn webkit_web_view_load_html(view: W, html: *const c_char, base: *const c_char);
    fn webkit_web_view_go_back(view: W);
    fn webkit_web_view_go_forward(view: W);
    fn webkit_web_view_can_go_back(view: W) -> gboolean;
    fn webkit_web_view_can_go_forward(view: W) -> gboolean;
    fn webkit_web_view_reload(view: W);
    fn webkit_web_view_stop_loading(view: W);
    fn webkit_web_view_is_loading(view: W) -> gboolean;
    fn webkit_web_view_get_uri(view: W) -> *const c_char;
    fn webkit_web_view_get_title(view: W) -> *const c_char;
    fn webkit_web_view_set_zoom_level(view: W, level: f64);
    fn webkit_web_view_get_zoom_level(view: W) -> f64;
    fn webkit_web_view_get_find_controller(view: W) -> W;
    fn webkit_web_view_get_settings(view: W) -> W;
    fn webkit_settings_set_default_font_size(settings: W, size: u32);
    fn webkit_find_controller_search(fc: W, text: *const c_char, options: u32, max: u32);
    fn webkit_find_controller_search_next(fc: W);
    fn webkit_find_controller_search_previous(fc: W);
    fn webkit_find_controller_search_finish(fc: W);
    fn webkit_download_set_destination(download: W, uri: *const c_char);
    fn webkit_download_get_response(download: W) -> W;
    fn webkit_uri_response_get_suggested_filename(response: W) -> *const c_char;
}

fn cs(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_else(|_| CString::new("").unwrap())
}
unsafe fn cstr(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}
unsafe fn connect(instance: W, signal: &str, handler: *const c_void, data: *mut c_void) {
    g_signal_connect_data(
        instance,
        cs(signal).as_ptr(),
        handler,
        data,
        std::ptr::null(),
        0,
    );
}

#[repr(C)]
struct GdkEventKey {
    type_: i32,
    _pad: i32,
    window: W,
    send_event: i8,
    _pad2: [u8; 3],
    time: u32,
    state: u32,
    keyval: u32,
}

struct Tab {
    view: W,
    title_label: W,
    private: bool,
    zoom: f64,
}

struct App {
    window: W,
    notebook: W,
    address: W,
    status: W,
    back_btn: W,
    fwd_btn: W,
    stop_btn: W,
    star_btn: W,
    zoom_label: W,
    text_label: W,
    private_btn: W,
    find_bar: W,
    find_entry: W,
    tabs: Vec<Tab>,
    store: Store,
    private_window: bool,
    smoke: bool,
    panel_entries: Vec<model::Entry>,
    panel_kind: String,
    panel_window: W,
    download_ctxs: Vec<usize>,
}

impl App {
    fn current(&self) -> Option<usize> {
        let page = unsafe { gtk_notebook_get_current_page(self.notebook) };
        if page >= 0 && (page as usize) < self.tabs.len() {
            Some(page as usize)
        } else if self.tabs.is_empty() {
            None
        } else {
            Some(0)
        }
    }
    fn view(&self) -> W {
        self.current().map(|i| self.tabs[i].view).unwrap_or(NULL)
    }
    fn set_status(&self, text: &str) {
        unsafe { gtk_label_set_text(self.status, cs(text).as_ptr()) };
    }

    fn refresh_chrome(&mut self) {
        let view = self.view();
        if view.is_null() {
            return;
        }
        unsafe {
            gtk_widget_set_sensitive(self.back_btn, webkit_web_view_can_go_back(view));
            gtk_widget_set_sensitive(self.fwd_btn, webkit_web_view_can_go_forward(view));
            gtk_widget_set_sensitive(self.stop_btn, webkit_web_view_is_loading(view));
            let uri = cstr(webkit_web_view_get_uri(view));
            // Don't clobber the address bar while the user types:
            // only sync when it does not hold focus text diverging
            // is handled by callers (load/switch), typing keeps it.
            let shown =
                if uri.is_empty() || uri.starts_with("about:") || uri.starts_with("voyager:") {
                    String::new()
                } else {
                    uri.clone()
                };
            gtk_entry_set_text(self.address, cs(&shown).as_ptr());
            let starred = self.store.is_bookmarked(&uri);
            gtk_button_set_label(self.star_btn, cs(if starred { "★" } else { "☆" }).as_ptr());
            let zoom = webkit_web_view_get_zoom_level(view);
            gtk_label_set_text(
                self.zoom_label,
                cs(&format!("{}%", (zoom * 100.0).round() as i32)).as_ptr(),
            );
            gtk_label_set_text(
                self.text_label,
                cs(&format!("{}px", self.store.font_size)).as_ptr(),
            );
            let title = cstr(webkit_web_view_get_title(view));
            let priv_suffix = if self
                .current()
                .map(|i| self.tabs[i].private)
                .unwrap_or(false)
            {
                " — Private"
            } else {
                ""
            };
            gtk_window_set_title(
                self.window,
                cs(&format!(
                    "{}{} — Voyager",
                    if title.is_empty() {
                        "Voyager".into()
                    } else {
                        title
                    },
                    priv_suffix
                ))
                .as_ptr(),
            );
        }
    }

    fn load_in_current(&mut self, input: &str) {
        let uri = model::normalize(input);
        let Some(i) = self.current() else { return };
        let view = self.tabs[i].view;
        let private = self.tabs[i].private;
        unsafe {
            if uri == "voyager://start" {
                let html = model::start_page_html(&self.store, private);
                webkit_web_view_load_html(
                    view,
                    cs(&html).as_ptr(),
                    cs("voyager://start/").as_ptr(),
                );
            } else {
                webkit_web_view_load_uri(view, cs(&uri).as_ptr());
            }
        }
    }

    fn new_tab(&mut self, private: bool, uri: Option<&str>) {
        let view = unsafe {
            if private {
                let ctx = webkit_web_context_new_ephemeral();
                self.hook_downloads(ctx);
                webkit_web_view_new_with_context(ctx)
            } else {
                let v = webkit_web_view_new();
                self.hook_downloads(webkit_web_view_get_context(v));
                v
            }
        };
        unsafe {
            let settings = webkit_web_view_get_settings(view);
            webkit_settings_set_default_font_size(settings, self.store.font_size.max(10) as u32);
            let app_ptr = self as *mut App as *mut c_void;
            connect(
                view,
                "load-changed",
                on_load_changed as *const c_void,
                app_ptr,
            );
            connect(
                view,
                "notify::title",
                on_notify_title as *const c_void,
                app_ptr,
            );
            connect(view, "notify::uri", on_notify_uri as *const c_void, app_ptr);
            connect(view, "create", on_create as *const c_void, app_ptr);
        }
        // Tab label: title + close button.
        let (tab_box, title_label) = unsafe {
            let b = gtk_box_new(0, 4);
            let label = gtk_label_new(cs(if private { "Private" } else { "Start Page" }).as_ptr());
            gtk_box_pack_start(b, label, 0, 0, 2);
            let close = gtk_button_new_with_label(cs("×").as_ptr());
            gtk_style_context_add_class(
                gtk_widget_get_style_context(close),
                cs("tab-close").as_ptr(),
            );
            // Close identifies its view via a leaked box of the ptr.
            let holder = Box::into_raw(Box::new(view as usize)) as *mut c_void;
            let pair = Box::into_raw(Box::new((self as *mut App, holder))) as *mut c_void;
            connect(close, "clicked", on_tab_close as *const c_void, pair);
            gtk_box_pack_start(b, close, 0, 0, 0);
            gtk_widget_show_all(b);
            (b, label)
        };
        self.tabs.push(Tab {
            view,
            title_label,
            private,
            zoom: 1.0,
        });
        unsafe {
            let page = gtk_notebook_append_page(self.notebook, view, tab_box);
            gtk_notebook_set_tab_reorderable(self.notebook, view, 1);
            gtk_widget_show_all(self.notebook);
            gtk_notebook_set_current_page(self.notebook, page);
        }
        match uri {
            Some(u) => self.load_in_current(u),
            None => self.load_in_current("voyager://start"),
        }
        self.refresh_chrome();
    }

    fn close_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        if self.tabs.len() == 1 {
            // Last tab: reset to start page instead of empty window.
            self.load_in_current("voyager://start");
            return;
        }
        self.tabs.remove(idx);
        unsafe { gtk_notebook_remove_page(self.notebook, idx as i32) };
        self.refresh_chrome();
    }

    fn hook_downloads(&mut self, ctx: W) {
        if ctx.is_null() || self.download_ctxs.contains(&(ctx as usize)) {
            return;
        }
        self.download_ctxs.push(ctx as usize);
        unsafe {
            connect(
                ctx,
                "download-started",
                on_download_started as *const c_void,
                self as *mut App as *mut c_void,
            );
        }
    }

    fn show_panel(&mut self, kind: &str) {
        if !self.panel_window.is_null() {
            unsafe { gtk_widget_destroy(self.panel_window) };
            self.panel_window = NULL;
        }
        self.panel_kind = kind.to_string();
        self.panel_entries = match kind {
            "bookmarks" => self.store.bookmarks.clone(),
            "history" => self.store.history.clone(),
            _ => self.store.downloads.clone(),
        };
        let title = match kind {
            "bookmarks" => "Bookmarks",
            "history" => "History",
            _ => "Downloads",
        };
        unsafe {
            let win = gtk_window_new(0);
            self.panel_window = win;
            gtk_window_set_title(win, cs(&format!("{} — Voyager", title)).as_ptr());
            gtk_window_set_default_size(win, 560, 440);
            gtk_window_set_transient_for(win, self.window);
            let vbox = gtk_box_new(1, 6);
            gtk_container_add(win, vbox);
            let head = gtk_label_new(
                cs(&format!(
                    "{} ({}) — click to open{}",
                    title,
                    self.panel_entries.len(),
                    if kind == "downloads" {
                        " the downloaded file"
                    } else {
                        ""
                    }
                ))
                .as_ptr(),
            );
            gtk_box_pack_start(vbox, head, 0, 0, 6);
            if kind != "bookmarks" {
                let clear = gtk_button_new_with_label(
                    cs(if kind == "history" {
                        "Clear History"
                    } else {
                        "Clear Downloads List"
                    })
                    .as_ptr(),
                );
                connect(
                    clear,
                    "clicked",
                    on_button as *const c_void,
                    (self as *mut App as usize, 90usize).into_raw(),
                );
                gtk_box_pack_start(vbox, clear, 0, 0, 2);
            }
            let scroll = gtk_scrolled_window_new(NULL, NULL);
            let list = gtk_list_box_new();
            connect(
                list,
                "row-activated",
                on_panel_row as *const c_void,
                self as *mut App as *mut c_void,
            );
            if self.panel_entries.is_empty() {
                let row = gtk_list_box_row_new();
                gtk_container_add(
                    row,
                    gtk_label_new(
                        cs(match kind {
                            "bookmarks" => "No bookmarks yet — press ☆ on a page.",
                            "history" => "No history yet.",
                            _ => "No downloads yet.",
                        })
                        .as_ptr(),
                    ),
                );
                gtk_container_add(list, row);
            }
            for e in &self.panel_entries {
                let row = gtk_list_box_row_new();
                let label = gtk_label_new(cs(&format!("{}\n{}", e.title, e.url)).as_ptr());
                gtk_container_add(row, label);
                gtk_container_add(list, row);
            }
            gtk_container_add(scroll, list);
            gtk_box_pack_start(vbox, scroll, 1, 1, 0);
            gtk_widget_show_all(win);
        }
    }

    fn action(&mut self, code: usize) {
        let view = self.view();
        match code {
            1 => unsafe {
                if !view.is_null() {
                    webkit_web_view_go_back(view)
                }
            },
            2 => unsafe {
                if !view.is_null() {
                    webkit_web_view_go_forward(view)
                }
            },
            3 => unsafe {
                if !view.is_null() {
                    webkit_web_view_reload(view)
                }
            },
            4 => unsafe {
                if !view.is_null() {
                    webkit_web_view_stop_loading(view)
                }
            },
            5 => {
                // star bookmark
                if !view.is_null() {
                    let (title, uri) = unsafe {
                        (
                            cstr(webkit_web_view_get_title(view)),
                            cstr(webkit_web_view_get_uri(view)),
                        )
                    };
                    if !uri.is_empty() && !uri.starts_with("about:") {
                        let on = self.store.toggle_bookmark(&title, &uri);
                        self.store.save();
                        self.set_status(if on {
                            "Bookmarked ★"
                        } else {
                            "Bookmark removed"
                        });
                        self.refresh_chrome();
                    }
                }
            }
            6 => {
                let p = self.private_window || self.private_toggle();
                self.new_tab(p, None);
            }
            7 => self.show_panel("bookmarks"),
            8 => self.show_panel("history"),
            9 => self.show_panel("downloads"),
            10 => unsafe {
                // find toggle
                gtk_widget_show_all(self.find_bar);
                gtk_widget_grab_focus(self.find_entry);
            },
            11 => self.zoom_by(0.9),
            12 => self.zoom_by(1.0 / 0.9),
            13 => self.text_by(-1),
            14 => self.text_by(1),
            15 => self.load_in_current("voyager://start"),
            16 => {
                // private new tab explicitly
                self.new_tab(true, None);
                self.set_status("Private tab: ephemeral session, no history");
            }
            20 => self.find_step(true),
            21 => self.find_step(false),
            22 => unsafe {
                // find close
                if !view.is_null() {
                    webkit_find_controller_search_finish(webkit_web_view_get_find_controller(view));
                }
                gtk_widget_hide(self.find_bar);
            },
            90 => {
                // clear history/downloads from panel
                if self.panel_kind == "history" {
                    self.store.history.clear();
                } else {
                    self.store.downloads.clear();
                }
                self.store.save();
                let kind = self.panel_kind.clone();
                self.show_panel(&kind);
            }
            _ => {}
        }
        if code <= 4 {
            self.refresh_chrome();
        }
    }

    fn private_toggle(&self) -> bool {
        unsafe { gtk_toggle_button_get_active(self.private_btn) != 0 }
    }

    fn zoom_by(&mut self, factor: f64) {
        if let Some(i) = self.current() {
            self.tabs[i].zoom = (self.tabs[i].zoom * factor).clamp(0.25, 5.0);
            let z = self.tabs[i].zoom;
            unsafe { webkit_web_view_set_zoom_level(self.tabs[i].view, z) };
            self.refresh_chrome();
        }
    }
    fn zoom_reset(&mut self) {
        if let Some(i) = self.current() {
            self.tabs[i].zoom = 1.0;
            unsafe { webkit_web_view_set_zoom_level(self.tabs[i].view, 1.0) };
            self.refresh_chrome();
        }
    }
    fn text_by(&mut self, delta: i32) {
        self.store.font_size = (self.store.font_size + delta).clamp(10, 32);
        self.store.save();
        for tab in &self.tabs {
            unsafe {
                webkit_settings_set_default_font_size(
                    webkit_web_view_get_settings(tab.view),
                    self.store.font_size as u32,
                );
            }
        }
        self.set_status(&format!("Reader text size {}px", self.store.font_size));
        self.refresh_chrome();
    }
    fn find_step(&mut self, next: bool) {
        let view = self.view();
        if view.is_null() {
            return;
        }
        unsafe {
            let text = cstr(gtk_entry_get_text(self.find_entry));
            let fc = webkit_web_view_get_find_controller(view);
            if text.is_empty() {
                webkit_find_controller_search_finish(fc);
                return;
            }
            // CASE_INSENSITIVE | WRAP_AROUND
            webkit_find_controller_search(fc, cs(&text).as_ptr(), (1 << 0) | (1 << 4), 1000);
            if next {
                webkit_find_controller_search_next(fc);
            } else {
                webkit_find_controller_search_previous(fc);
            }
        }
    }
}

// Button user-data: (app ptr, code) boxed once per button.
trait IntoRaw {
    fn into_raw(self) -> *mut c_void;
}
impl IntoRaw for (usize, usize) {
    fn into_raw(self) -> *mut c_void {
        Box::into_raw(Box::new(self)) as *mut c_void
    }
}

extern "C" fn on_button(_w: W, data: *mut c_void) {
    let (app, code) = unsafe { *(data as *const (usize, usize)) };
    let app = unsafe { &mut *(app as *mut App) };
    app.action(code);
}
extern "C" fn on_address_activate(entry: W, data: *mut c_void) {
    let app = unsafe { &mut *(data as *mut App) };
    let text = unsafe { cstr(gtk_entry_get_text(entry)) };
    app.load_in_current(&text);
}
extern "C" fn on_find_activate(_entry: W, data: *mut c_void) {
    let app = unsafe { &mut *(data as *mut App) };
    app.find_step(true);
}
extern "C" fn on_tab_close(_w: W, data: *mut c_void) {
    let (app_ptr, holder) = unsafe { *(data as *const (*mut App, *mut c_void)) };
    let view = unsafe { *(holder as *const usize) } as W;
    let app = unsafe { &mut *app_ptr };
    if let Some(idx) = app.tabs.iter().position(|t| t.view == view) {
        app.close_tab(idx);
    }
}
extern "C" fn on_switch_page(_nb: W, _page: W, _num: i32, data: *mut c_void) {
    let app = unsafe { &mut *(data as *mut App) };
    // Notebook page changes after signal; refresh on timeout tick
    // would race, so refresh directly (current page already set
    // for switch-page in GTK3) and again via idle timeout.
    app.refresh_chrome();
    unsafe {
        g_timeout_add(30, on_refresh_tick as *const c_void, data);
    }
}
extern "C" fn on_refresh_tick(data: *mut c_void) -> gboolean {
    let app = unsafe { &mut *(data as *mut App) };
    app.refresh_chrome();
    0
}
extern "C" fn on_notify_title(view: W, _pspec: W, data: *mut c_void) {
    let app = unsafe { &mut *(data as *mut App) };
    let title = unsafe { cstr(webkit_web_view_get_title(view)) };
    if let Some(tab) = app.tabs.iter().find(|t| t.view == view) {
        let short: String = title.chars().take(28).collect();
        unsafe {
            gtk_label_set_text(
                tab.title_label,
                cs(if short.is_empty() {
                    "Start Page"
                } else {
                    &short
                })
                .as_ptr(),
            );
        }
    }
    if app.view() == view {
        app.refresh_chrome();
    }
}
extern "C" fn on_notify_uri(view: W, _pspec: W, data: *mut c_void) {
    let app = unsafe { &mut *(data as *mut App) };
    if app.view() == view {
        app.refresh_chrome();
    }
}
extern "C" fn on_load_changed(view: W, event: i32, data: *mut c_void) {
    let app = unsafe { &mut *(data as *mut App) };
    let (uri, title, loading) = unsafe {
        (
            cstr(webkit_web_view_get_uri(view)),
            cstr(webkit_web_view_get_title(view)),
            webkit_web_view_is_loading(view) != 0,
        )
    };
    if event == 3 {
        // WEBKIT_LOAD_FINISHED
        let private = app
            .tabs
            .iter()
            .find(|t| t.view == view)
            .map(|t| t.private)
            .unwrap_or(false);
        if !private && !uri.is_empty() && !uri.starts_with("about:") {
            app.store.record_history(&title, &uri);
            app.store.save();
        }
        println!("VOYAGER_LOADED uri={} title={}", uri, title);
        app.set_status(&format!(
            "Loaded {}",
            if uri.is_empty() { "start page" } else { &uri }
        ));
        if app.smoke {
            unsafe { g_timeout_add(400, on_smoke_quit as *const c_void, data) };
        }
    } else if loading {
        app.set_status(&format!("Loading {}…", uri));
    }
    if app.view() == view {
        app.refresh_chrome();
    }
}
extern "C" fn on_smoke_quit(_data: *mut c_void) -> gboolean {
    unsafe { gtk_main_quit() };
    0
}
extern "C" fn on_create(_view: W, _nav: W, data: *mut c_void) -> W {
    // target=_blank / window.open: open a real new tab and hand
    // WebKit its view (returning NULL would drop the navigation).
    let app = unsafe { &mut *(data as *mut App) };
    let private = app.current().map(|i| app.tabs[i].private).unwrap_or(false);
    app.new_tab(private, Some("about:blank"));
    app.view()
}
extern "C" fn on_panel_row(_list: W, row: W, data: *mut c_void) {
    let app = unsafe { &mut *(data as *mut App) };
    let idx = unsafe { gtk_list_box_row_get_index(row) };
    if idx < 0 || idx as usize >= app.panel_entries.len() {
        return;
    }
    let entry = app.panel_entries[idx as usize].clone();
    if !app.panel_window.is_null() {
        unsafe { gtk_widget_destroy(app.panel_window) };
        app.panel_window = NULL;
    }
    if app.panel_kind == "downloads" {
        app.load_in_current(&format!("file://{}", entry.url));
    } else {
        app.load_in_current(&entry.url);
    }
}
extern "C" fn on_download_started(_ctx: W, download: W, data: *mut c_void) {
    let app = unsafe { &mut *(data as *mut App) };
    app.set_status("Download started…");
    unsafe {
        connect(
            download,
            "decide-destination",
            on_decide_destination as *const c_void,
            data,
        );
        connect(
            download,
            "finished",
            on_download_finished as *const c_void,
            data,
        );
        connect(
            download,
            "failed",
            on_download_failed as *const c_void,
            data,
        );
    }
}
extern "C" fn on_decide_destination(
    download: W,
    suggested: *const c_char,
    data: *mut c_void,
) -> gboolean {
    let app = unsafe { &mut *(data as *mut App) };
    let mut name = unsafe { cstr(suggested) };
    if name.is_empty() {
        let resp = unsafe { webkit_download_get_response(download) };
        if !resp.is_null() {
            name = unsafe { cstr(webkit_uri_response_get_suggested_filename(resp)) };
        }
    }
    if name.is_empty() {
        name = "download".into();
    }
    let name = name.rsplit('/').next().unwrap_or("download").to_string();
    let dir = model::downloads_dir();
    let mut dest = dir.join(&name);
    let mut n = 1;
    while dest.exists() {
        let stem = dest
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or(name.clone());
        let ext = dest
            .extension()
            .map(|s| format!(".{}", s.to_string_lossy()))
            .unwrap_or_default();
        // Recompute from original name to avoid "file (1) (2)".
        let orig_stem = std::path::Path::new(&name)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or(stem);
        dest = dir.join(format!("{} ({}){}", orig_stem, n, ext));
        n += 1;
    }
    let uri = format!("file://{}", dest.display());
    unsafe { webkit_download_set_destination(download, cs(&uri).as_ptr()) };
    app.store
        .record_download(&name, &dest.display().to_string());
    app.store.save();
    app.set_status(&format!("Downloading {} → {}", name, dest.display()));
    println!("VOYAGER_DOWNLOAD dest={}", dest.display());
    1 // TRUE: destination decided
}
extern "C" fn on_download_finished(_download: W, data: *mut c_void) {
    let app = unsafe { &mut *(data as *mut App) };
    app.set_status("Download finished — see Downloads");
    println!("VOYAGER_DOWNLOAD_FINISHED");
}
extern "C" fn on_download_failed(_download: W, _error: W, data: *mut c_void) {
    let app = unsafe { &mut *(data as *mut App) };
    app.set_status("Download failed");
    println!("VOYAGER_DOWNLOAD_FAILED");
}
extern "C" fn on_delete(_w: W, _event: W, _data: *mut c_void) -> gboolean {
    unsafe { gtk_main_quit() };
    0
}
extern "C" fn on_key_press(_w: W, event: *mut GdkEventKey, data: *mut c_void) -> gboolean {
    let app = unsafe { &mut *(data as *mut App) };
    let (state, keyval) = unsafe { ((*event).state, (*event).keyval) };
    let ctrl = state & 4 != 0;
    let alt = state & 8 != 0;
    match (ctrl, alt, keyval) {
        (true, _, 0x74) => {
            // Ctrl+T
            let p = app.private_window || app.private_toggle();
            app.new_tab(p, None);
            1
        }
        (true, _, 0x77) => {
            // Ctrl+W
            if let Some(i) = app.current() {
                app.close_tab(i);
            }
            1
        }
        (true, _, 0x6c) => unsafe {
            // Ctrl+L
            gtk_widget_grab_focus(app.address);
            gtk_editable_select_region(app.address, 0, -1);
            1
        },
        (true, _, 0x72) => {
            app.action(3);
            1
        } // Ctrl+R
        (true, _, 0x66) => {
            app.action(10);
            1
        } // Ctrl+F
        (true, _, 0x64) => {
            app.action(5);
            1
        } // Ctrl+D bookmark
        (true, _, 0x2b) | (true, _, 0x3d) => {
            app.zoom_by(1.0 / 0.9);
            1
        }
        (true, _, 0x2d) => {
            app.zoom_by(0.9);
            1
        }
        (true, _, 0x30) => {
            app.zoom_reset();
            1
        }
        (_, true, 0xff51) => {
            app.action(1);
            1
        } // Alt+Left
        (_, true, 0xff53) => {
            app.action(2);
            1
        } // Alt+Right
        (_, _, 0xffc2) => {
            app.action(3);
            1
        } // F5
        _ => 0,
    }
}

// r300fix5 (owner: Voyager icons white/bad in dark mode):
// chrome CSS was hardcoded light with NO ink colour, so in
// Markhor Dark the GTK theme's white text landed on white
// buttons — glyphs invisible. Both variants now set ink
// explicitly and the dark variant matches dark chrome;
// mode is read from the Markhor theme config (the same
// file every other app follows), auto by hour like the
// theme's own auto mode.
const CSS_LIGHT: &str = "
window { background: #ececf0; color: #1d1d1f; }
.toolbar { background: linear-gradient(#f6f6f8, #e8e8ec); padding: 6px 8px; border-bottom: 1px solid #c8c8ce; }
.toolbar button { background: #ffffff; color: #1d1d1f; border: 1px solid #c8c8ce; border-radius: 7px; padding: 3px 9px; min-height: 24px; }
.toolbar button:hover { background: #f0f0f5; }
.toolbar button:disabled { color: #b0b0b8; background: #f2f2f5; }
.toolbar button:checked { background: #1d1d1f; color: #ffffff; }
.address { border-radius: 9px; padding: 5px 12px; background: #ffffff; color: #1d1d1f; border: 1px solid #c8c8ce; }
notebook { background: #ececf0; }
notebook header { background: #dcdce2; }
notebook tab { background: #e4e4ea; color: #1d1d1f; border-radius: 8px 8px 0 0; padding: 4px 10px; margin: 2px 1px 0 1px; }
notebook tab:checked { background: #ffffff; color: #1d1d1f; }
.tab-close { background: transparent; color: inherit; border: none; padding: 0 2px; min-height: 16px; }
.statusbar { background: #f0f0f3; padding: 3px 10px; border-top: 1px solid #d4d4da; color: #55555c; font-size: 12px; }
.findbar { background: #f6f6f8; padding: 5px 8px; border-bottom: 1px solid #d4d4da; }
";
const CSS_DARK: &str = "
window { background: #2c2c2e; color: #f5f5f7; }
.toolbar { background: linear-gradient(#3a3a3c, #2c2c2e); padding: 6px 8px; border-bottom: 1px solid #48484a; }
.toolbar button { background: #48484a; color: #f5f5f7; border: 1px solid #5a5a5e; border-radius: 7px; padding: 3px 9px; min-height: 24px; }
.toolbar button:hover { background: #55555a; }
.toolbar button:disabled { color: #8e8e93; background: #3a3a3c; }
.toolbar button:checked { background: #f5f5f7; color: #1d1d1f; }
.address { border-radius: 9px; padding: 5px 12px; background: #1c1c1e; color: #f5f5f7; border: 1px solid #48484a; }
notebook { background: #2c2c2e; }
notebook header { background: #242426; }
notebook tab { background: #3a3a3c; color: #d1d1d6; border-radius: 8px 8px 0 0; padding: 4px 10px; margin: 2px 1px 0 1px; }
notebook tab:checked { background: #48484a; color: #f5f5f7; }
.tab-close { background: transparent; color: inherit; border: none; padding: 0 2px; min-height: 16px; }
.statusbar { background: #242426; padding: 3px 10px; border-top: 1px solid #48484a; color: #aeaeb2; font-size: 12px; }
.findbar { background: #3a3a3c; padding: 5px 8px; border-bottom: 1px solid #48484a; }
";

fn dark_chrome() -> bool {
    let cfg = std::env::var("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| {
            std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default())
                .join(".config")
        })
        .join("markhor/theme.toml");
    let mode = std::fs::read_to_string(cfg).ok().and_then(|text| {
        text.lines().find_map(|l| {
            let l = l.trim();
            l.strip_prefix("mode")?
                .trim_start()
                .strip_prefix('=')?
                .trim()
                .trim_matches('"')
                .to_string()
                .into()
        })
    });
    match mode.as_deref() {
        Some("dark") | Some("high-contrast") => true,
        Some("auto") => {
            // Theme auto: dark 19:00-07:00 local (localtime).
            #[repr(C)]
            struct Tm { tm_sec: i32, tm_min: i32, tm_hour: i32, tm_mday: i32,
                        tm_mon: i32, tm_year: i32, tm_wday: i32, tm_yday: i32,
                        tm_isdst: i32, tm_gmtoff: i64, tm_zone: *const c_char }
            extern "C" { fn time(t: *mut i64) -> i64;
                          fn localtime_r(t: *const i64, tm: *mut Tm) -> *mut Tm; }
            let hour = unsafe {
                let mut now: i64 = 0;
                time(&mut now);
                let mut tm = Tm { tm_sec: 0, tm_min: 0, tm_hour: 12, tm_mday: 0,
                    tm_mon: 0, tm_year: 0, tm_wday: 0, tm_yday: 0, tm_isdst: 0,
                    tm_gmtoff: 0, tm_zone: std::ptr::null() };
                localtime_r(&now, &mut tm);
                tm.tm_hour
            };
            hour >= 19 || hour < 7
        }
        _ => false,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("Usage: markhor-voyager [--private] [--smoke] [url]");
        return;
    }
    let private_window = args.iter().any(|a| a == "--private");
    let smoke = args.iter().any(|a| a == "--smoke");
    let start_url = args.iter().skip(1).find(|a| !a.starts_with('-')).cloned();

    unsafe { gtk_init(null_mut(), null_mut()) };

    // Leak the App: GTK callbacks hold this pointer for the
    // process lifetime (single window app).
    let app = Box::leak(Box::new(App {
        window: NULL,
        notebook: NULL,
        address: NULL,
        status: NULL,
        back_btn: NULL,
        fwd_btn: NULL,
        stop_btn: NULL,
        star_btn: NULL,
        zoom_label: NULL,
        text_label: NULL,
        private_btn: NULL,
        find_bar: NULL,
        find_entry: NULL,
        tabs: Vec::new(),
        store: Store::load(),
        private_window,
        smoke,
        panel_entries: Vec::new(),
        panel_kind: String::new(),
        panel_window: NULL,
        download_ctxs: Vec::new(),
    }));
    let app_ptr = app as *mut App as *mut c_void;
    let app_usize = app as *mut App as usize;

    unsafe {
        // CSS
        let provider = gtk_css_provider_new();
        gtk_css_provider_load_from_data(provider, cs(if dark_chrome() { CSS_DARK } else { CSS_LIGHT }).as_ptr(), -1, null_mut());
        gtk_style_context_add_provider_for_screen(gdk_screen_get_default(), provider, 600);

        let window = gtk_window_new(0);
        app.window = window;
        gtk_window_set_title(
            window,
            cs(if private_window {
                "Voyager — Private"
            } else {
                "Voyager"
            })
            .as_ptr(),
        );
        gtk_window_set_default_size(window, 1180, 760);
        connect(window, "delete-event", on_delete as *const c_void, app_ptr);
        connect(
            window,
            "key-press-event",
            on_key_press as *const c_void,
            app_ptr,
        );

        let vbox = gtk_box_new(1, 0);
        gtk_container_add(window, vbox);

        // Toolbar (mac-style: nav cluster, pill address, actions).
        let toolbar = gtk_box_new(0, 6);
        gtk_style_context_add_class(
            gtk_widget_get_style_context(toolbar),
            cs("toolbar").as_ptr(),
        );
        let mk_btn = |label: &str, code: usize, tip: &str| -> W {
            let b = gtk_button_new_with_label(cs(label).as_ptr());
            let _ = tip;
            connect(
                b,
                "clicked",
                on_button as *const c_void,
                (app_usize, code).into_raw(),
            );
            gtk_box_pack_start(toolbar, b, 0, 0, 0);
            b
        };
        app.back_btn = mk_btn("‹", 1, "Back");
        app.fwd_btn = mk_btn("›", 2, "Forward");
        mk_btn("↻", 3, "Reload");
        app.stop_btn = mk_btn("✕", 4, "Stop");
        mk_btn("⌂", 15, "Start page");

        let address = gtk_entry_new();
        app.address = address;
        gtk_entry_set_placeholder_text(address, cs("Search or enter website name").as_ptr());
        gtk_style_context_add_class(
            gtk_widget_get_style_context(address),
            cs("address").as_ptr(),
        );
        connect(
            address,
            "activate",
            on_address_activate as *const c_void,
            app_ptr,
        );
        gtk_box_pack_start(toolbar, address, 1, 1, 4);

        app.star_btn = mk_btn("☆", 5, "Bookmark");
        mk_btn("+", 6, "New tab");
        let private_btn = gtk_toggle_button_new_with_label(cs("Private").as_ptr());
        app.private_btn = private_btn;
        if private_window {
            gtk_toggle_button_set_active(private_btn, 1);
        }
        gtk_box_pack_start(toolbar, private_btn, 0, 0, 0);
        gtk_box_pack_start(vbox, toolbar, 0, 0, 0);

        // Secondary bar: library + find + zoom + reader text.
        let bar2 = gtk_box_new(0, 6);
        gtk_style_context_add_class(gtk_widget_get_style_context(bar2), cs("toolbar").as_ptr());
        let mk2 = |label: &str, code: usize| -> W {
            let b = gtk_button_new_with_label(cs(label).as_ptr());
            connect(
                b,
                "clicked",
                on_button as *const c_void,
                (app_usize, code).into_raw(),
            );
            gtk_box_pack_start(bar2, b, 0, 0, 0);
            b
        };
        mk2("Bookmarks", 7);
        mk2("History", 8);
        mk2("Downloads", 9);
        mk2("Find", 10);
        mk2("Private Tab", 16);
        let spacer = gtk_label_new(cs("").as_ptr());
        gtk_box_pack_start(bar2, spacer, 1, 1, 0);
        mk2("A−", 13);
        app.text_label = gtk_label_new(cs(&format!("{}px", app.store.font_size)).as_ptr());
        gtk_box_pack_start(bar2, app.text_label, 0, 0, 2);
        mk2("A+", 14);
        mk2("−", 11);
        app.zoom_label = gtk_label_new(cs("100%").as_ptr());
        gtk_box_pack_start(bar2, app.zoom_label, 0, 0, 2);
        mk2("+", 12);
        gtk_box_pack_start(vbox, bar2, 0, 0, 0);

        // Find bar (hidden until Ctrl+F / Find).
        let find_bar = gtk_box_new(0, 6);
        app.find_bar = find_bar;
        gtk_style_context_add_class(
            gtk_widget_get_style_context(find_bar),
            cs("findbar").as_ptr(),
        );
        gtk_box_pack_start(find_bar, gtk_label_new(cs("Find:").as_ptr()), 0, 0, 2);
        let find_entry = gtk_entry_new();
        app.find_entry = find_entry;
        gtk_entry_set_placeholder_text(find_entry, cs("Text on this page").as_ptr());
        connect(
            find_entry,
            "activate",
            on_find_activate as *const c_void,
            app_ptr,
        );
        gtk_box_pack_start(find_bar, find_entry, 1, 1, 2);
        for (label, code) in [("Next", 20usize), ("Previous", 21), ("Done", 22)] {
            let b = gtk_button_new_with_label(cs(label).as_ptr());
            connect(
                b,
                "clicked",
                on_button as *const c_void,
                (app_usize, code).into_raw(),
            );
            gtk_box_pack_start(find_bar, b, 0, 0, 0);
        }
        gtk_box_pack_start(vbox, find_bar, 0, 0, 0);

        let notebook = gtk_notebook_new();
        app.notebook = notebook;
        connect(
            notebook,
            "switch-page",
            on_switch_page as *const c_void,
            app_ptr,
        );
        gtk_box_pack_start(vbox, notebook, 1, 1, 0);

        let status = gtk_label_new(cs("Voyager").as_ptr());
        app.status = status;
        gtk_style_context_add_class(
            gtk_widget_get_style_context(status),
            cs("statusbar").as_ptr(),
        );
        gtk_box_pack_start(vbox, status, 0, 0, 0);

        // Default context downloads hook (tabs also hook theirs).
        app.hook_downloads(webkit_web_context_get_default());

        gtk_widget_show_all(window);
        gtk_widget_hide(find_bar);

        app.new_tab(private_window, start_url.as_deref());
        if private_window {
            app.set_status("Private window: ephemeral session, history is not recorded");
        }
        println!(
            "VOYAGER_READY private={} tabs={}",
            private_window,
            app.tabs.len()
        );
        gtk_main();
    }
}
