//! The phone's own browser, on the Browser tab (phone.rs): Android's WebView, which the activity
//! lays over the tab's page where [`place`] says (android/…/Browser.kt), under the bar the app
//! draws (the address, reload, the menu). A download a page starts in it comes to MDM with its
//! cookies, referrer and User-Agent ([`decide`]), as the browser add-on hands one over on the
//! desktop: Android gives no app a way into another browser's downloads.
//!
//! Built everywhere: the phone preview (`MDM_PHONE`) draws the tab with no page in it, and the
//! tests run here. Only Android has a WebView to place ([`crate::android`]).

// What the WebView hands over (a download, its state) comes only on Android.
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// The search engines Options → Browser offers: its name, the address of a search (`%s`: the
/// words), and its home page (the browser's first page while Options names none).
pub const SEARCH_ENGINES: [(&str, &str, &str); 3] = [
    (
        "Google",
        "https://www.google.com/search?q=%s",
        "https://www.google.com/",
    ),
    (
        "DuckDuckGo",
        "https://duckduckgo.com/?q=%s",
        "https://duckduckgo.com/",
    ),
    (
        "Bing",
        "https://www.bing.com/search?q=%s",
        "https://www.bing.com/",
    ),
];

/// The search Options starts with: Google's (the maintainer's choice, #2133).
pub const DEFAULT_SEARCH: &str = SEARCH_ENGINES[0].1;

/// How the page goes, as the WebView last said (Browser.kt's `nativeState`).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct State {
    /// The page's address (empty before the first page).
    pub url: String,
    pub title: String,
    /// How far it has loaded, 0 to 100.
    pub progress: u8,
    pub loading: bool,
    /// Whether Back and Forward have a page to go to.
    pub back: bool,
    pub forward: bool,
    /// A video plays in full screen over the page (Back leaves it first).
    pub full_screen: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// The page's [`State`] (the default before the WebView has said anything).
pub fn state() -> State {
    STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_default()
}

/// The WebView's new [`State`], as JSON (Browser.kt); false when it isn't one.
pub fn set_state(json: &str) -> bool {
    match serde_json::from_str::<State>(json) {
        Ok(s) => {
            *STATE.lock().unwrap_or_else(|e| e.into_inner()) = Some(s);
            true
        }
        Err(e) => {
            tracing::warn!("the browser's state: {e}");
            false
        }
    }
}

/// Where the WebView goes on the screen, and how it browses: told to Browser.kt whenever any of
/// it changes ([`place`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    /// Shown: the Browser tab is in front and nothing (a page, a sheet, a menu) is over it.
    pub shown: bool,
    /// Its rectangle in the window's pixels (the surface the app draws on).
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// The address is being typed in the app's bar: the WebView lets go of the keyboard.
    pub editing: bool,
    /// The first page, when the WebView has none yet.
    pub home: String,
    pub javascript: bool,
    /// Private browsing: no cookies or site data kept once the app goes to the background.
    pub private: bool,
    /// The app's theme is dark: pages that have a dark look of their own show it.
    pub dark: bool,
    /// The words Browser.kt shows, in the interface's language ([`Words`]).
    pub words: Words,
    /// The interface's language (`de`, `pt-BR`): the video button's words are the add-on's in
    /// it.
    pub language: String,
}

/// What Browser.kt says itself (a link's menu, a short notice), in the interface's language.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Words {
    pub download: String,
    pub copy: String,
    pub open: String,
    /// A file the page made itself (`blob:`, `data:`).
    #[serde(rename = "pageFile")]
    pub page_file: String,
    /// Left to Android's downloads (`{name}`: the file's name).
    pub system: String,
    /// A file the page made itself, saved (`{name}`: its name).
    pub saved: String,
}

impl Words {
    pub fn now() -> Words {
        use crate::i18n::t;
        Words {
            // i18n: the phone's browser: a link's long-press menu
            download: t("Download with Mister Download Manager").to_owned(),
            // i18n: the phone's browser: a link's long-press menu
            copy: t("Copy link").to_owned(),
            // i18n: the phone's browser: a link's long-press menu: open the link in the browser
            open: t("Open link").to_owned(),
            page_file: t(
                // i18n: the phone's browser: a download the page made itself (a blob: or data: address), which MDM can't take
                "This page made the file itself, so Mister Download Manager can't download it.",
            )
            .to_owned(),
            // i18n: the phone's browser: a file Options leave alone, downloaded by Android instead; {name} = the file's name
            system: t("Android is downloading {name}").to_owned(),
            // i18n: the phone's browser: a file the page made itself, saved in the phone's Download folder; {name} = the file's name
            saved: t("{name} is saved in Download/MisterDownloadManager").to_owned(),
        }
    }
}

/// The [`Place`] last told, so each change is told once.
static PLACED: Mutex<Option<Place>> = Mutex::new(None);

/// The WebView where `p` says. Nothing is told when it is where it was.
pub fn place(p: Place) {
    let mut placed = PLACED.lock().unwrap_or_else(|e| e.into_inner());
    if placed.as_ref() == Some(&p) {
        return;
    }
    // Hidden it stays hidden, wherever the rectangle would have been.
    if !p.shown && placed.as_ref().is_some_and(|was| !was.shown) {
        return;
    }
    if let Ok(json) = serde_json::to_string(&p) {
        act("place", &json);
    }
    *placed = Some(p);
}

/// The WebView hidden (the Browser tab left, or the phone's layout gone).
pub fn hide() {
    place(Place::default());
}

/// One of the browser's actions, done by the WebView: `go` (`arg`: an address), `back`,
/// `forward`, `reload`, `stop`, `clear` (every cookie and every site's data), `place` (a
/// [`Place`] as JSON). Nothing on a system without one.
pub fn act(op: &str, arg: &str) {
    #[cfg(target_os = "android")]
    crate::android::browser(op, arg);
    #[cfg(not(target_os = "android"))]
    let _ = (op, arg);
}

/// What the address bar's text `typed` opens: an address as it is (`https://` added when it has
/// none), or a search for the words with `search` (`%s` where they go). None for nothing typed.
pub fn address_of(typed: &str, search: &str) -> Option<String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return None;
    }
    let lower = typed.to_ascii_lowercase();
    if ["http://", "https://", "ftp://", "magnet:"]
        .iter()
        .any(|s| lower.starts_with(s))
    {
        return Some(typed.to_owned());
    }
    // A host: no space, a dot inside (example.com, 192.168.1.1:8080/x) or localhost.
    let host = typed.split(['/', '?', '#']).next().unwrap_or("");
    let host_name = host.rsplit_once(':').map_or(host, |(h, port)| {
        if port.chars().all(|c| c.is_ascii_digit()) {
            h
        } else {
            host
        }
    });
    let looks_like_host = !typed.contains(char::is_whitespace)
        && (host_name.eq_ignore_ascii_case("localhost")
            || (host_name.contains('.')
                && !host_name.starts_with('.')
                && !host_name.ends_with('.')
                && host_name
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '.' || c == '-')));
    if looks_like_host {
        return Some(format!("https://{typed}"));
    }
    let search = if search.contains("%s") {
        search
    } else {
        DEFAULT_SEARCH
    };
    let words: String = url::form_urlencoded::byte_serialize(typed.as_bytes()).collect();
    Some(search.replacen("%s", &words, 1))
}

/// The browser's first page: Options' home page, else the search engine's own (the site of
/// `search`), else Google's.
pub fn home_of(home: &str, search: &str) -> String {
    if let Some(a) = address_of(home, DEFAULT_SEARCH) {
        return a;
    }
    SEARCH_ENGINES
        .iter()
        .find(|(_, s, _)| *s == search)
        .map(|(_, _, h)| (*h).to_owned())
        .or_else(|| {
            let u = url::Url::parse(&search.replace("%s", "")).ok()?;
            Some(format!("{}://{}/", u.scheme(), u.host_str()?))
        })
        .unwrap_or_else(|| SEARCH_ENGINES[0].2.to_owned())
}

/// A download the page started (Browser.kt's download listener), or a link's "Download with
/// MDM" (`explicit`), as the WebView describes it.
#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Found {
    pub url: String,
    /// The page it was started from (the WebView's address then): its Referer.
    pub page: String,
    /// The WebView's cookies for `url` (`CookieManager.getCookie`), HttpOnly ones too.
    pub cookies: Option<String>,
    pub user_agent: Option<String>,
    /// The server's `Content-Disposition`, as it sent it. Its name is read here as the engine
    /// reads it for any download (`mdm_engine::naming::disposition_name`): the WebView's own
    /// guess (`URLUtil.guessFileName`) turns `movie.mkv`, served as
    /// `application/octet-stream`, into `movie.bin`.
    pub disposition: Option<String>,
    /// Its length, when the server said (-1 or 0: not known).
    pub size: Option<i64>,
    pub mime: Option<String>,
    /// From private browsing.
    pub private: bool,
    /// The person asked for it (a link's long press → Download with MDM): Options' rules don't
    /// apply, as the add-on's right-click "Download with Mister Download Manager".
    pub explicit: bool,
    /// A form's download: the fields it posted (page.js saw the form sent), posted again by MDM,
    /// and their type (`application/x-www-form-urlencoded`).
    pub post: Option<String>,
    pub post_type: Option<String>,
}

/// What becomes of a [`Found`] download ([`decide`]).
#[derive(Debug)]
pub enum Verdict {
    /// MDM takes it: Download File Info opens with this.
    Take(Box<mdm_ipc::Command>),
    /// Options' rules leave it to the system (Browser.kt hands it to Android's DownloadManager,
    /// with the same cookies), as the add-on leaves such a file to the browser.
    System(mdm_ipc::capture::Declined),
    /// Not a download at all (not http, https or ftp).
    Refused,
}

/// The browser's name in Options' rules: never in their list of browsers, so never unticked
/// there (the browser is MDM's own).
pub const BROWSER: &str = "Mister Download Manager";

/// What becomes of `f` under `rules` (Options → File types: the types, the sites and addresses
/// left alone, the smallest size; Torrent settings' switch), as the add-on and its host decide
/// for a browser's download (crates/nmhost `verdict`). Integration being off or a browser
/// unticked in Options doesn't count: they are about other browsers.
pub fn decide(f: Found, rules: &mdm_ipc::capture::CaptureRules) -> Verdict {
    let url = f.url.trim().to_owned();
    let lower = url.to_ascii_lowercase();
    if !["http://", "https://", "ftp://", "ftps://"]
        .iter()
        .any(|s| lower.starts_with(s))
    {
        return Verdict::Refused;
    }
    let page = Some(f.page.trim().to_owned()).filter(|p| {
        let p = p.to_ascii_lowercase();
        p.starts_with("http://") || p.starts_with("https://")
    });
    let size = f
        .size
        .and_then(|s| u64::try_from(s).ok())
        .filter(|s| *s > 0);
    // The server's own name; without one, MDM names the file from the server's answer, as for
    // a link pasted into Add URL.
    let name = f
        .disposition
        .as_deref()
        .and_then(mdm_engine::naming::disposition_name)
        .map(|n| n.rsplit(['/', '\\']).next().unwrap_or(&n).trim().to_owned())
        .filter(|n| !n.is_empty())
        .map(|n| n.chars().take(255).collect::<String>());
    if !f.explicit {
        let mut rules = rules.clone();
        rules.advanced_integration = true;
        rules.browsers.clear();
        // Options' file types read the server's name, else the address's own, else the type's
        // extension. A file nothing types (no name, application/octet-stream) is taken: the
        // person started it in MDM's own browser, and MDM finds its name and type in its
        // answer, its first bytes if need be.
        let typed = name.clone().or_else(|| typed_name(&url, f.mime.as_deref()));
        let verdict = match &typed {
            Some(file) => rules.accepts(&url, file, BROWSER, page.as_deref()),
            None => left_alone(&rules, &url, page.as_deref()),
        };
        if let Err(why) = verdict {
            return Verdict::System(why);
        }
        if rules.too_small(size) {
            return Verdict::System(mdm_ipc::capture::Declined::Small);
        }
    }
    let clean = |s: Option<String>| s.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    Verdict::Take(Box::new(mdm_ipc::Command {
        url: Some(url),
        referer: page.clone(),
        page_url: page,
        cookies: clean(f.cookies),
        user_agent: clean(f.user_agent),
        name,
        size,
        mime: clean(f.mime).filter(|m| m != "application/octet-stream"),
        post_type: clean(f.post_type).filter(|_| f.post.is_some()),
        post: f.post,
        private: f.private,
        ..Default::default()
    }))
}

/// The answer to one of the add-on's video button's messages from a page of the phone's browser
/// (page.js sends what the add-on sends its host): read and answered by the host's own code
/// (crates/nmhost), the app asked with `ask_app` and handed commands with `hand`. The button
/// never shows on a site this edition doesn't download from (edition.rs).
pub fn button_reply(
    m: &mdm_nmhost::Message,
    rules: &mdm_ipc::capture::CaptureRules,
    ask_app: impl Fn(&mdm_ipc::Command) -> Result<String, mdm_ipc::SendError>,
    hand: impl Fn(mdm_ipc::Command),
) -> mdm_nmhost::Reply {
    use mdm_nmhost::Reply;
    // Options' rules for MDM's own browser: integration and the browsers' list are other
    // browsers' business ([`decide`]).
    let mut rules = rules.clone();
    rules.advanced_integration = true;
    rules.browsers.clear();
    let refused = |a: &str| crate::edition::refused(a).is_some();
    if m.panel {
        if refused(&m.url) || m.referrer.as_deref().is_some_and(refused) {
            return Reply::default();
        }
        return mdm_nmhost::panel_reply(m, &rules, BROWSER);
    }
    if let Some(ask) = mdm_nmhost::menu_ask(m) {
        return mdm_nmhost::quality_answer(ask, m, &rules, BROWSER, ask_app).0;
    }
    if let Some(cmd) = mdm_nmhost::button_command(m) {
        hand(cmd);
        return Reply::done();
    }
    if m.video {
        return match mdm_nmhost::video_command(m, &rules, BROWSER) {
            Ok(cmd) => {
                hand(cmd);
                Reply::done()
            }
            Err((why, error)) => Reply::failed(why, error),
        };
    }
    Reply::failed("refused", "not one of the download button's messages")
}

/// The Download video page's command for the page at `url` (the browser menu's "Download video
/// from this page"), with the page's `cookies` (a Cookie header) and the WebView's `user_agent`,
/// as the add-on's button sends them: yt-dlp looks it up as the browser sees it (a site's bot
/// check, a signed-in page).
pub fn page_video(
    url: &str,
    cookies: Option<String>,
    user_agent: Option<String>,
    private: bool,
) -> mdm_ipc::Command {
    let jar = cookies
        .as_deref()
        .map(|c| cookie_jar(url, c))
        .unwrap_or_default();
    mdm_ipc::Command {
        video_page: Some(url.to_owned()),
        cookies: cookies.filter(|c| !c.trim().is_empty()),
        cookie_jar: jar,
        user_agent: user_agent.filter(|a| !a.trim().is_empty()),
        private,
        ..Default::default()
    }
}

/// A Cookie header's cookies for `url` as a cookie jar (yt-dlp's file): each for that host only,
/// path `/`, secure on https, as BrowserBridge.kt builds them for the add-on's button.
fn cookie_jar(url: &str, header: &str) -> Vec<mdm_ipc::BrowserCookie> {
    let Ok(u) = url::Url::parse(url) else {
        return Vec::new();
    };
    let Some(host) = u.host_str() else {
        return Vec::new();
    };
    header
        .split(';')
        .filter_map(|pair| {
            let (name, value) = pair.split_once('=')?;
            let name = name.trim();
            (!name.is_empty()).then(|| mdm_ipc::BrowserCookie {
                name: name.to_owned(),
                value: value.trim().to_owned(),
                domain: host.to_owned(),
                host_only: true,
                path: "/".to_owned(),
                secure: u.scheme() == "https",
                expires: None,
            })
        })
        .collect()
}

/// A name for Options' file types when the server gave none: the address's own when it has an
/// extension, else one with the extension `mime` names. None when neither says the type.
fn typed_name(url: &str, mime: Option<&str>) -> Option<String> {
    let own = url::Url::parse(url)
        .ok()
        .map(|u| mdm_engine::naming::address_name(&u))
        .unwrap_or_default();
    let typed = |n: &str| {
        n.rsplit_once('.')
            .is_some_and(|(stem, ext)| !stem.is_empty() && (1..=8).contains(&ext.len()))
    };
    if typed(&own) {
        return Some(own);
    }
    let ext = mime.and_then(mdm_engine::naming::type_extension)?;
    Some(format!(
        "{}.{ext}",
        if own.is_empty() { "download" } else { &own }
    ))
}

/// Options' sites and addresses left to the browser, for a file whose type nothing says
/// ([`CaptureRules::accepts`](mdm_ipc::capture::CaptureRules::accepts) without its file types).
fn left_alone(
    rules: &mdm_ipc::capture::CaptureRules,
    url: &str,
    page: Option<&str>,
) -> Result<(), mdm_ipc::capture::Declined> {
    use mdm_ipc::capture::Declined;
    if rules.site_excluded(url) || page.is_some_and(|p| rules.site_excluded(p)) {
        return Err(Declined::Site);
    }
    if rules
        .excluded_addresses
        .iter()
        .any(|p| mdm_ipc::capture::address_matches(p, url))
    {
        return Err(Declined::Address);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_addresses_open_and_words_are_searched() {
        let g = DEFAULT_SEARCH;
        assert_eq!(
            address_of("example.com", g).as_deref(),
            Some("https://example.com")
        );
        assert_eq!(
            address_of(" http://x.org/a b ", g).as_deref(),
            Some("http://x.org/a b")
        );
        assert_eq!(
            address_of("192.168.1.5:8080/files", g).as_deref(),
            Some("https://192.168.1.5:8080/files")
        );
        assert_eq!(
            address_of("localhost:3000", g).as_deref(),
            Some("https://localhost:3000")
        );
        assert_eq!(
            address_of("ubuntu iso download", g).as_deref(),
            Some("https://www.google.com/search?q=ubuntu+iso+download")
        );
        assert_eq!(
            address_of("c++ & rust", SEARCH_ENGINES[1].1).as_deref(),
            Some("https://duckduckgo.com/?q=c%2B%2B+%26+rust")
        );
        assert_eq!(
            address_of("word", "no placeholder").as_deref(),
            Some("https://www.google.com/search?q=word")
        );
        assert_eq!(
            address_of("version 1.2", g).as_deref(),
            Some("https://www.google.com/search?q=version+1.2")
        );
        assert_eq!(address_of("   ", g), None);
        assert!(address_of("magnet:?xt=urn:btih:abc", g).is_some_and(|a| a.starts_with("magnet:")));
    }

    #[test]
    fn the_first_page_is_options_or_the_search_engines() {
        assert_eq!(home_of("", DEFAULT_SEARCH), "https://www.google.com/");
        assert_eq!(home_of("", SEARCH_ENGINES[1].1), "https://duckduckgo.com/");
        assert_eq!(
            home_of("", "https://search.example.org/find?q=%s"),
            "https://search.example.org/"
        );
        assert_eq!(
            home_of("news.example.com", DEFAULT_SEARCH),
            "https://news.example.com"
        );
    }

    #[test]
    fn the_state_is_read_from_the_webviews_json() {
        assert!(set_state(
            r#"{"url":"https://a.example/","title":"A","progress":40,"loading":true,"back":true,"forward":false}"#
        ));
        let s = state();
        assert_eq!(s.url, "https://a.example/");
        assert_eq!(s.progress, 40);
        assert!(s.back && s.loading && !s.forward && !s.full_screen);
        assert!(!set_state("not json"));
    }

    fn rules() -> mdm_ipc::capture::CaptureRules {
        mdm_ipc::capture::CaptureRules {
            auto_types: "ZIP ISO MP4".into(),
            excluded_sites: "left.example".into(),
            capture_min_kb: 100,
            ..Default::default()
        }
    }

    fn found(url: &str, name: &str) -> Found {
        Found {
            url: url.into(),
            page: "https://files.example/list".into(),
            cookies: Some("sid=42; theme=dark".into()),
            user_agent: Some("Mozilla/5.0 (Linux; Android 14)".into()),
            disposition: Some(format!("attachment; filename=\"{name}\"")),
            size: Some(5_000_000),
            mime: Some("application/zip".into()),
            ..Default::default()
        }
    }

    #[test]
    fn a_download_comes_with_its_cookies_referrer_and_user_agent() {
        let Verdict::Take(cmd) = decide(found("https://cdn.example/a.zip?t=1", "a.zip"), &rules())
        else {
            panic!("not taken");
        };
        assert_eq!(cmd.url.as_deref(), Some("https://cdn.example/a.zip?t=1"));
        assert_eq!(cmd.referer.as_deref(), Some("https://files.example/list"));
        assert_eq!(cmd.page_url.as_deref(), Some("https://files.example/list"));
        assert_eq!(cmd.cookies.as_deref(), Some("sid=42; theme=dark"));
        assert_eq!(
            cmd.user_agent.as_deref(),
            Some("Mozilla/5.0 (Linux; Android 14)")
        );
        assert_eq!(cmd.name.as_deref(), Some("a.zip"));
        assert_eq!(cmd.size, Some(5_000_000));
        assert_eq!(cmd.mime.as_deref(), Some("application/zip"));
        assert!(!cmd.private && !cmd.silent);
    }

    #[test]
    fn options_rules_leave_some_downloads_to_the_system() {
        use mdm_ipc::capture::Declined;
        let r = rules();
        // Not in File types.
        let system = |f: Found| match decide(f, &r) {
            Verdict::System(why) => Some(why),
            _ => None,
        };
        assert_eq!(
            system(found("https://x.example/notes.txt", "notes.txt")),
            Some(Declined::FileType)
        );
        // From a site left alone, or linked from one.
        assert_eq!(
            system(found("https://left.example/a.zip", "a.zip")),
            Some(Declined::Site)
        );
        let mut from_left = found("https://cdn.example/a.zip", "a.zip");
        from_left.page = "https://www.left.example/page".into();
        assert_eq!(system(from_left), Some(Declined::Site));
        // Smaller than Options' least size.
        let mut small = found("https://x.example/a.zip", "a.zip");
        small.size = Some(10_000);
        assert_eq!(system(small), Some(Declined::Small));
        // Integration off and browsers unticked are other browsers' business.
        let mut off = rules();
        off.advanced_integration = false;
        off.browsers = vec![(BROWSER.to_owned(), false)];
        assert!(matches!(
            decide(found("https://x.example/a.zip", "a.zip"), &off),
            Verdict::Take(_)
        ));
        // Asked for by a long press: taken whatever the rules say.
        let mut asked = found("https://x.example/notes.txt", "notes.txt");
        asked.explicit = true;
        assert!(matches!(decide(asked, &r), Verdict::Take(_)));
    }

    #[test]
    fn the_menus_page_video_goes_with_the_pages_cookies_and_user_agent() {
        let cmd = page_video(
            "https://www.youtube.com/watch?v=x",
            Some("VISITOR_INFO1_LIVE=abc; YSC=def".into()),
            Some("Mozilla/5.0 (Linux; Android 15)".into()),
            false,
        );
        assert_eq!(
            cmd.video_page.as_deref(),
            Some("https://www.youtube.com/watch?v=x")
        );
        assert_eq!(
            cmd.cookies.as_deref(),
            Some("VISITOR_INFO1_LIVE=abc; YSC=def")
        );
        assert_eq!(
            cmd.user_agent.as_deref(),
            Some("Mozilla/5.0 (Linux; Android 15)")
        );
        assert_eq!(cmd.cookie_jar.len(), 2);
        assert_eq!(cmd.cookie_jar[0].name, "VISITOR_INFO1_LIVE");
        assert_eq!(cmd.cookie_jar[1].value, "def");
        assert_eq!(cmd.cookie_jar[0].domain, "www.youtube.com");
        assert!(cmd.cookie_jar[0].host_only && cmd.cookie_jar[0].secure);
        let bare = page_video("https://v.example/1", None, None, true);
        assert!(bare.cookies.is_none() && bare.cookie_jar.is_empty() && bare.private);
    }

    fn message(json: &str) -> mdm_nmhost::Message {
        serde_json::from_str(json).expect("a message")
    }

    #[test]
    fn the_video_button_is_answered_by_the_hosts_own_code() {
        let mut r = rules();
        r.video_panel = true;
        r.video_panel_compact = true;
        let never = |_: &mdm_ipc::Command| -> Result<String, mdm_ipc::SendError> {
            panic!("the app isn't asked")
        };
        let ignore = |_: mdm_ipc::Command| {};
        // May it show? Options' rules, integration off or not.
        r.advanced_integration = false;
        let reply = button_reply(
            &message(r#"{"panel":true,"url":"https://v.example/watch/1"}"#),
            &r,
            never,
            ignore,
        );
        let json = serde_json::to_value(&reply).unwrap();
        assert_eq!(json["ok"], true);
        assert_eq!(json["compact"], true);
        r.video_panel_sites = "v.example".into();
        let reply = button_reply(
            &message(r#"{"panel":true,"url":"https://v.example/watch/1"}"#),
            &r,
            never,
            ignore,
        );
        assert!(!reply.ok);
        r.video_panel_sites.clear();
        // A look-up asks the app, and its answer comes back as the host gives it.
        let asked = std::cell::RefCell::new(None);
        let ask = |cmd: &mdm_ipc::Command| {
            *asked.borrow_mut() = Some(cmd.clone());
            Ok(r#"{"state":"pending","token":"abc"}"#.to_owned())
        };
        let reply = button_reply(
            &message(
                r#"{"videoLookup":{"page":"https://v.example/watch/1","title":"One"},"cookies":"sid=1","userAgent":"UA","private":true}"#,
            ),
            &r,
            ask,
            ignore,
        );
        let cmd = asked.borrow().clone().expect("the app was asked");
        let lookup = cmd.video_lookup.expect("a look-up");
        assert_eq!(lookup.address, "https://v.example/watch/1");
        assert_eq!(lookup.title.as_deref(), Some("One"));
        assert_eq!(cmd.cookies.as_deref(), Some("sid=1"));
        assert_eq!(cmd.user_agent.as_deref(), Some("UA"));
        assert!(cmd.private && cmd.startup);
        let json = serde_json::to_value(&reply).unwrap();
        assert_eq!(json["lookup"]["state"], "pending");
        // The button's click hands the Download video window's command over.
        let handed = std::cell::RefCell::new(Vec::new());
        let hand = |cmd: mdm_ipc::Command| handed.borrow_mut().push(cmd);
        let reply = button_reply(
            &message(
                r#"{"video":true,"url":"https://v.example/watch/1","src":"https://cdn.example/1.mp4","direct":true}"#,
            ),
            &r,
            never,
            hand,
        );
        assert!(reply.ok);
        let cmd = handed.borrow_mut().pop().expect("handed over");
        assert_eq!(cmd.video_page.as_deref(), Some("https://cdn.example/1.mp4"));
        assert!(cmd.video_direct);
        // Hide it on this site.
        let reply = button_reply(&message(r#"{"hideSite":"v.example"}"#), &r, never, hand);
        assert!(reply.ok);
        assert_eq!(
            handed
                .borrow_mut()
                .pop()
                .and_then(|c| c.panel_hide_site)
                .as_deref(),
            Some("v.example")
        );
        // Anything else: refused, nothing handed over.
        let reply = button_reply(
            &message(r#"{"url":"https://x.example/a.zip"}"#),
            &r,
            never,
            hand,
        );
        assert!(!reply.ok);
        assert!(handed.borrow().is_empty());
    }

    #[test]
    fn odd_values_are_cleaned_or_refused() {
        let r = rules();
        assert!(matches!(
            decide(found("blob:https://x/1", "a.zip"), &r),
            Verdict::Refused
        ));
        assert!(matches!(
            decide(found("javascript:alert(1)", "a.zip"), &r),
            Verdict::Refused
        ));
        let mut f = found("https://x.example/a.zip", "../../etc/a.zip");
        f.size = Some(-1);
        f.cookies = Some("  ".into());
        f.mime = Some("application/octet-stream".into());
        f.page = "about:blank".into();
        f.private = true;
        let Verdict::Take(cmd) = decide(f, &r) else {
            panic!("not taken");
        };
        assert_eq!(cmd.name.as_deref(), Some("a.zip"));
        assert_eq!(cmd.size, None);
        assert_eq!(cmd.cookies, None);
        assert_eq!(cmd.mime, None);
        assert_eq!(cmd.referer, None);
        assert!(cmd.private);
        // A form's download posts its fields again.
        let mut form = found("https://x.example/get", "report.zip");
        form.post = Some("id=42&kind=zip".into());
        form.post_type = Some("application/x-www-form-urlencoded".into());
        let Verdict::Take(cmd) = decide(form, &r) else {
            panic!("not taken");
        };
        assert_eq!(cmd.post.as_deref(), Some("id=42&kind=zip"));
        assert_eq!(
            cmd.post_type.as_deref(),
            Some("application/x-www-form-urlencoded")
        );
        // No Content-Disposition: the name is left to the server's answer, as for a pasted
        // link; the address's own (or the type's) says the type for Options.
        let mut g = found("https://cdn.example/files/movie.mkv?sig=1", "");
        g.disposition = None;
        g.mime = Some("application/octet-stream".into());
        let mut mkv = rules();
        mkv.auto_types = "MKV".into();
        let Verdict::Take(cmd) = decide(g, &mkv) else {
            panic!("not taken");
        };
        assert_eq!(cmd.name, None);
        assert_eq!(cmd.mime, None);
        let mut by_type = found("https://cdn.example/get?id=7", "");
        by_type.disposition = None;
        by_type.mime = Some("video/x-matroska".into());
        assert!(matches!(decide(by_type, &mkv), Verdict::Take(_)));
        // Nothing says its type: taken, its name found in the server's answer.
        let mut untyped = found("https://cdn.example/h/8d0e", "");
        untyped.disposition = None;
        untyped.mime = Some("application/octet-stream".into());
        assert!(matches!(decide(untyped, &mkv), Verdict::Take(_)));
        // ... unless its site is left to the browser.
        let mut left = found("https://left.example/h/8d0e", "");
        left.disposition = None;
        assert!(matches!(decide(left, &r), Verdict::System(_)));
        // The server's name, the way it sent it (RFC 8187 first), never the WebView's `.bin`.
        let mut cd = found("https://x.r2.example/h/8d0e", "");
        cd.disposition = Some(
            "attachment; filename=\"The Odyssey.bin\"; filename*=UTF-8''The%20Odyssey%20(2026).mkv"
                .into(),
        );
        let Verdict::Take(cmd) = decide(cd, &mkv) else {
            panic!("not taken");
        };
        assert_eq!(cmd.name.as_deref(), Some("The Odyssey (2026).mkv"));
    }
}
