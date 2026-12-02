//! Small things the apps ask of the browser: events, storage, new tabs, where text sits, and requests.

use std::future::Future;

use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Event, EventTarget, Request, RequestCache, RequestInit, Response, Storage};

use crate::draw::{css, MONO};
use crate::rows::LINE_H;

/// Whether `url` is a web address: the only kind that's safe to open. Text from elsewhere can name others,
/// like `javascript:`, which would run in this page.
pub fn openable(url: &str) -> bool {
    let scheme = url.trim_start().split(':').next().unwrap_or_default().to_ascii_lowercase();
    url.contains(':') && (scheme == "http" || scheme == "https")
}

/// Opens a web address in a new tab, which gets no handle on this page. Anything else is ignored.
pub fn open_url(url: &str) {
    if openable(url) {
        let _ = web_sys::window().unwrap().open_with_url_and_target_and_features(url, "_blank", "noopener");
    }
}

pub fn listen<E: JsCast + 'static>(target: &EventTarget, name: &str, mut f: impl FnMut(E) + 'static) {
    let cb = Closure::<dyn FnMut(Event)>::new(move |e: Event| f(e.unchecked_into()));
    target.add_event_listener_with_callback(name, cb.as_ref().unchecked_ref()).unwrap();
    cb.forget();
}

/// Where the browser puts the text baseline in a `LINE_H`-tall line of the monospace font.
/// An empty inline-block's bottom sits on the baseline.
pub fn measure_baseline(document: &web_sys::Document) -> f64 {
    let line = document.create_element("div").unwrap();
    let style = format!("position: fixed; visibility: hidden; font: {}; line-height: {LINE_H}px", css(MONO));
    let _ = line.set_attribute("style", &style);
    line.set_inner_html("<span style=\"display: inline-block\"></span>x");
    let body = document.body().unwrap();
    let _ = body.append_child(&line);
    let marker = line.first_element_child().unwrap();
    let baseline = marker.get_bounding_client_rect().bottom() - line.get_bounding_client_rect().top();
    line.remove();
    baseline
}

/// Shows the browser's offer to install the app, which the page keeps when the browser makes one. False when
/// there's none to show: the browser makes none, or the app is installed already.
pub fn install() -> bool {
    let window: JsValue = web_sys::window().unwrap().into();
    let name = JsValue::from_str("installPrompt");
    let Ok(offer) = js_sys::Reflect::get(&window, &name) else { return false };
    let Ok(show) = js_sys::Reflect::get(&offer, &"prompt".into()).and_then(|show| show.dyn_into::<js_sys::Function>()) else { return false };
    // An offer can be shown once.
    let _ = js_sys::Reflect::set(&window, &name, &JsValue::UNDEFINED);
    show.call0(&offer).is_ok()
}

/// Asks the page's data.js to save what the app keeps in the browser to a file (`exportData`), or to load it
/// back from one (`importData`).
pub fn move_data(ask: &str, app: &str) {
    let window: JsValue = web_sys::window().unwrap().into();
    if let Ok(ask) = js_sys::Reflect::get(&window, &ask.into()).and_then(|ask| ask.dyn_into::<js_sys::Function>()) {
        let _ = ask.call1(&window, &app.into());
    }
}

pub fn storage() -> Option<Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

/// Whether the page was opened as a demo, with `?demo` in its address. An app then answers from sample data
/// of its own, and keeps what it stores apart from what it stores when used for real.
pub fn demo() -> bool {
    thread_local!(static DEMO: bool = web_sys::window().and_then(|w| w.location().search().ok()).is_some_and(|q| q.trim_start_matches('?').split('&').any(|part| part == "demo")));
    DEMO.with(|demo| *demo)
}

fn stored(key: &str) -> String {
    if demo() { format!("demo.{key}") } else { key.to_string() }
}

pub fn load_item(key: &str) -> Option<String> {
    storage()?.get_item(&stored(key)).ok()?
}

pub fn save_item(key: &str, value: &str) {
    if let Some(s) = storage() {
        let _ = s.set_item(&stored(key), value);
    }
}

/// What a server answered.
pub struct Reply {
    /// Whether its status says the request worked.
    pub ok: bool,
    pub status: u16,
    pub status_text: String,
    pub text: String,
}

/// Sends a request with fetch. It's on its way by the time this returns, so starting several before
/// awaiting any runs them side by side. The error is for when nothing answered. A `body` is sent as JSON.
pub fn fetch(method: &str, url: &str, headers: &[(&str, &str)], body: Option<&str>) -> impl Future<Output = Result<Reply, String>> {
    // Listened to from the start, so a request that fails before it's awaited isn't an unhandled rejection.
    let sent = send(method, url, headers, body).map(JsFuture::from);
    async move {
        let response: Response = sent?.await.map_err(js_error)?.unchecked_into();
        let text = JsFuture::from(response.text().map_err(js_error)?).await.map_err(js_error)?;
        Ok(Reply { ok: response.ok(), status: response.status(), status_text: response.status_text(), text: text.as_string().unwrap_or_default() })
    }
}

fn send(method: &str, url: &str, headers: &[(&str, &str)], body: Option<&str>) -> Result<js_sys::Promise, String> {
    let init = RequestInit::new();
    init.set_method(method);
    // Revalidate instead of trusting the browser's cached copy, which can be a minute old.
    init.set_cache(RequestCache::NoCache);
    if let Some(body) = body {
        init.set_body(&JsValue::from_str(body));
    }
    let request = Request::new_with_str_and_init(url, &init).map_err(js_error)?;
    let content = body.map(|_| ("Content-Type", "application/json"));
    for (name, value) in headers.iter().copied().chain(content) {
        request.headers().set(name, value).map_err(js_error)?;
    }
    Ok(web_sys::window().unwrap().fetch_with_request(&request))
}

fn js_error(e: JsValue) -> String {
    e.as_string().or_else(|| e.dyn_ref::<js_sys::Error>().map(|e| e.message().into())).unwrap_or_else(|| "network error".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_open() {
        assert!(openable("https://example.com/x") && openable("http://127.0.0.1:8089/browse/A-1") && openable(" HTTPS://EXAMPLE.COM"));
        for url in ["javascript:alert(1)", " JavaScript:alert(1)", "data:text/html,x", "file:///etc/passwd", "vbscript:x", "//example.com", "example.com", "", "http"] {
            assert!(!openable(url), "{url}");
        }
    }
}

/// Whether the system asks for light on dark.
pub fn system_dark() -> bool {
    web_sys::window().and_then(|window| window.match_media("(prefers-color-scheme: dark)").ok().flatten()).is_some_and(|scheme| scheme.matches())
}

/// Calls `f` whenever the system changes between light and dark.
pub fn on_scheme_change(f: impl FnMut(Event) + 'static) {
    if let Some(scheme) = web_sys::window().and_then(|window| window.match_media("(prefers-color-scheme: dark)").ok().flatten()) {
        listen(&scheme, "change", f);
    }
}

/// Gives the page's own elements a theme's colours, as the variables its CSS reads.
pub fn apply_theme(theme: &crate::theme::Theme) {
    let Some(root) = web_sys::window().and_then(|window| window.document()).and_then(|document| document.document_element()) else { return };
    let Ok(root) = root.dyn_into::<web_sys::HtmlElement>() else { return };
    for (name, value) in crate::theme::css(theme) {
        let _ = root.style().set_property(name, value);
    }
}
