//! The browser add-on's messages and their answers, for the native messaging host (main.rs) and
//! for the phone's own browser (crates/app's browser.rs), which answers the add-on's own video
//! button (extension/video.js) inside the app: one reading of each message, one command for the
//! app, one answer, wherever the button runs.

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// A message from the extension.
#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Message {
    /// Only asking for the capture rules (the file types to offer). `hello` (the extension
    /// installed, or the browser started) asks the same and tells the app it is there.
    pub rules: bool,
    pub hello: bool,
    /// The extension's version.
    pub v: Option<String>,
    pub url: String,
    pub referrer: Option<String>,
    /// The web page the download was started from, whole (#607; `mdm_ipc::Command::page_url`).
    pub page_url: Option<String>,
    pub cookies: Option<String>,
    /// The browser's cookies with their domains and flags (`mdm_ipc::Command::cookie_jar`): a
    /// video's, or a file's for every host its download went through (#1540); an older
    /// extension sends none.
    pub cookie_jar: Vec<mdm_ipc::BrowserCookie>,
    pub user_agent: Option<String>,
    /// `navigator.userAgentData` brands: Brave and Opera name themselves there, not in the
    /// User-Agent; Firefox's forks add the name `runtime.getBrowserInfo` gives ("Zen").
    pub brands: Vec<String>,
    pub filename: Option<String>,
    /// `filename` is only the address's, the browser having had no other (#948: Chromium, a file
    /// it would show or play, made a download by the extension's rule, which drops the answer's
    /// own name): Options' file types are checked by it, but the app names the file from the
    /// server's answer, as with no name at all.
    pub name_guessed: bool,
    /// Where the browser's redirects from `url` ended.
    pub final_url: Option<String>,
    /// The browser's own download: its size (bytes, when known) and type.
    pub size: Option<u64>,
    pub mime: Option<String>,
    /// A form's download: the body to post again, and its Content-Type.
    pub post: Option<String>,
    pub post_type: Option<String>,
    /// From a private window.
    pub private: bool,
    /// The browser's proxy for `url` (#42): its address, or its auto-config script, and whether it
    /// asked for a login (see mdm_ipc::Command).
    pub proxy: Option<String>,
    pub proxy_pac: Option<String>,
    pub proxy_login: bool,
    /// The user asked for this download (right-click → Download with Mister Download Manager):
    /// Options' automatic-capture rules don't apply, as IDM's "Download with IDM" takes any link.
    pub explicit: bool,
    /// May the download button show over videos on page `url`? With `referrer`: the tab's
    /// address, when `url` is a frame embedded from another page (its site counts too, #532).
    pub panel: bool,
    /// The download button was clicked: `url` is the video's page, `src` the video's own
    /// address when the page plays a plain file (not a stream assembled in the page), or the
    /// manifest of the stream its player loaded. With `explicit`, the toolbar button's list of
    /// the tab's media asked for it (#38).
    pub video: bool,
    pub src: Option<String>,
    /// The page's title (`video`): the tab's for a player in a frame of it, without the site's
    /// name (the extension's `withoutSiteName`).
    pub title: Option<String>,
    /// The button over a plain file (`src`, #703): it is downloaded as any file, at once.
    pub direct: bool,
    /// The button's "Download a part from here..." (`video`, #1662): the seconds into the video
    /// its player was at, where the part starts.
    pub part: Option<u32>,
    /// The button's "Show": the main window with the newest download of this address selected.
    pub show_download: Option<String>,
    /// The button's "Turn on": show it on this site (a host name) again.
    pub show_site: Option<String>,
    /// The button's menu: keep it off this site (a host name).
    pub hide_site: Option<String>,
    /// The button's menu: open its settings in Options (`page`: the toolbar button's popup asks
    /// for `general`).
    pub open_options: bool,
    pub page: Option<String>,
    /// The right-click menu: these links of a page or its selection.
    pub links: Vec<String>,
    /// With `links`: their part of a list too long for one message (`MAX_MESSAGE`), which the
    /// app puts back together. An older host ignores it and hands each part over as a list of
    /// its own, which Link grabber adds to the one it shows.
    pub links_part: Option<mdm_ipc::LinksPart>,
    /// With `links` (#1781): those that are pictures located on the page (Link grabber hides
    /// them while "Hide images located on this web page" is ticked). An older host ignores it,
    /// and they are listed as links.
    pub page_images: Vec<String>,
    /// The toolbar button: leave this site (a host name) to the browser.
    pub exclude_site: Option<String>,
    /// The popup's Undo (#404): take this host name off the excluded sites again.
    pub include_site: Option<String>,
    /// The toolbar button: bring Mister Download Manager's window up.
    pub open: bool,
    /// The extension left a download to the browser by Options' rules (it has them from
    /// `rules`) without asking about it: for MDM's log. Under its own key, with no `url`: an
    /// older host takes it for an address it can't download, and hands nothing over.
    pub declined: Option<Notice>,
    /// The video button's quality menu: look this video up (with the message's `cookies`,
    /// `cookieJar`, `userAgent` and `private`), ask how it goes, download the choice made. Under
    /// their own keys, with no `url`: an older host refuses them without effect.
    pub video_lookup: Option<LookupAsk>,
    pub video_poll: Option<PollAsk>,
    pub video_pick: Option<PickAsk>,
    /// With `video` and `videoLookup`: what the browser sent with `src` as its page's player
    /// asked for it (#900), sent again with it and each of its pieces. An older extension sends
    /// none: the page is the stream's Referer then, as before.
    pub fetched_with: FetchedWith,
    /// The toolbar button's list of downloads (#1496): the newest the running app has. Under
    /// its own key, with no `url`: an older host refuses it without effect.
    pub recent: Option<mdm_ipc::RecentAsk>,
    /// That list's buttons: one download acted on.
    pub download_act: Option<mdm_ipc::RecentAct>,
}

/// The headers the browser sent with a stream (`Message::fetched_with`): its Referer and Origin.
#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct FetchedWith {
    pub referer: Option<String>,
    pub origin: Option<String>,
}

impl FetchedWith {
    /// The Referer for `src` (some) fetched from `page`: the one the browser sent, else the page.
    /// None without `src` (the page itself is looked up).
    pub fn referer(&self, src: Option<&str>, page: &str) -> Option<String> {
        src?;
        Some(
            web_header(self.referer.as_deref())
                .unwrap_or(page)
                .to_owned(),
        )
    }

    /// The Origin the browser sent with `src`, if any (only with `src`).
    pub fn origin(&self, src: Option<&str>) -> Option<String> {
        src?;
        web_header(self.origin.as_deref()).map(str::to_owned)
    }
}

/// `v` when it is a web address fit for a header (http or https, no space or control character,
/// at most 8 KB): what the extension takes from the browser's own request.
pub fn web_header(v: Option<&str>) -> Option<&str> {
    v.map(str::trim).filter(|v| {
        (v.starts_with("http://") || v.starts_with("https://"))
            && v.len() <= 8192
            && !v.chars().any(|c| c.is_whitespace() || c.is_control())
    })
}

/// The quality menu's look-up: the video's page (as the button's click sends it), the video's
/// own file or its stream's manifest when the page plays one (`src`), the page's title, the
/// page's referrer, and the cookie store the tab is in (Firefox's containers).
#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct LookupAsk {
    pub page: String,
    pub src: Option<String>,
    pub title: Option<String>,
    pub referrer: Option<String>,
    pub store_id: Option<String>,
}

/// The quality menu: how is the look-up of `token` going?
#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct PollAsk {
    pub token: String,
}

/// The quality menu: the choice at `choice` of look-up `token`, made in a tab of cookie store
/// `store_id` (the message's `private` says whether in a private window).
#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct PickAsk {
    pub token: String,
    pub choice: usize,
    pub store_id: Option<String>,
}

/// A download the extension left to the browser: why (a `Declined` code, or `site-access`:
/// the browser doesn't let it read the site), its site and file name.
#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Notice {
    pub why: String,
    pub site: String,
    pub name: String,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reply {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Why it failed, for the extension to say and to link the help page's section
    /// (docs/browser-help.md): `not-running`, `too-large`, `refused`, `options`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<&'static str>,
    /// Mister Download Manager's version (this host comes with it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<&'static str>,
    /// For `rules`: Options → File types.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub types: Option<String>,
    /// For `rules`: whether this browser's downloads are taken at all (integration on, the
    /// browser captured), and the sites and addresses left to the browser; the extension leaves
    /// those alone without asking (the host checks again at each hand-off).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capture: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excluded_sites: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excluded_addresses: Option<Vec<String>>,
    /// For `rules`: also take listed types the browser would open itself (a PDF, an MP3).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opened: Option<bool>,
    /// For `rules`: files smaller than this (KB) stay with the browser.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_kb: Option<u64>,
    /// For `rules` when `capture` is false: why (`integration-off`, `browser`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capture_off: Option<&'static str>,
    /// For `rules`: whether a .torrent is taken (Torrent settings → "Open magnet links and
    /// .torrent files with Mister Download Manager", #1058); false, the extension leaves one to
    /// the browser (`torrents`). A host before it doesn't say: the extension takes them as listed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub torrents: Option<bool>,
    /// A download left to the browser by Options: which rule (a `Declined` code), for the
    /// extension to say (its popup).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub declined: Option<&'static str>,
    /// For `hello` and `rules`: this host and its app have the button's quality menu (they are
    /// installed together); without it the extension never asks for one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video_lookup: Option<bool>,
    /// The quality menu's answer: where the look-up is, or what became of the choice. Its
    /// states are never a `why`: they say nothing of whether MDM is reachable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lookup: Option<mdm_ipc::api::VideoLookupAnswer>,
    /// For `panel` when it may show (#1278): Options → Download panels → Button size is
    /// Compact (the round button over every video). An older host doesn't say: Automatic.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compact: Option<bool>,
    /// The same, Full: its words wherever they fit. Neither: Automatic, the round button in a
    /// feed and over a small player. An older host doesn't say (its Full was its default).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub full: Option<bool>,
    /// The same, its scale (#1923), percent (80 or 120; 100, the default, isn't sent).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<u16>,
    /// For `recent` (#1496): the app's list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recent: Option<mdm_ipc::api::RecentAnswer>,
    /// For `downloadAct`: what the app did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub act: Option<mdm_ipc::api::RecentActAnswer>,
    /// For `recent` and `downloadAct` when the app didn't answer them: `off` (no app running:
    /// neither starts one), `old` (an app older than the list, which knows neither), `busy`
    /// (it didn't answer in time).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_state: Option<&'static str>,
}

impl Reply {
    pub fn done() -> Reply {
        Reply {
            ok: true,
            ..Default::default()
        }
    }

    /// The quality menu's answer.
    pub fn lookup(answer: mdm_ipc::api::VideoLookupAnswer) -> Reply {
        Reply {
            ok: true,
            lookup: Some(answer),
            ..Default::default()
        }
    }

    pub fn failed(why: &'static str, error: impl Into<String>) -> Reply {
        Reply {
            why: Some(why),
            error: Some(error.into()),
            ..Default::default()
        }
    }
}

/// The Download video window's command for a video message: the page, or the video's own file
/// or its stream's manifest (`src`) fetched as from its page; or why it is refused (the reply's
/// `why` and `error`).
pub fn video_command(
    m: &Message,
    rules: &mdm_ipc::capture::CaptureRules,
    browser: &str,
) -> Result<mdm_ipc::Command, (&'static str, &'static str)> {
    if !(m.url.starts_with("http://") || m.url.starts_with("https://")) {
        return Err(("refused", "not an http(s) page"));
    }
    // The toolbar button's list of the tab's media (#38) asks for one explicitly: whether the
    // button over videos shows on this site doesn't matter then.
    if !m.explicit && !rules.panel_on(&m.url, m.referrer.as_deref(), browser) {
        return Err(("options", "the video button is off here"));
    }
    // The video clicked, not the page's first one (a feed plays many): its own file when there
    // is one, fetched as from its page.
    let src = m
        .src
        .clone()
        .filter(|s| s.starts_with("http://") || s.starts_with("https://"));
    // A stream or file of the page's, fetched as the browser fetched it (#900): with the Referer
    // and Origin its player sent, else from the page.
    let referer = match &src {
        Some(s) => m.fetched_with.referer(Some(s), &m.url),
        None => m.referrer.clone().filter(|r| !r.is_empty()),
    };
    let origin = m.fetched_with.origin(src.as_deref());
    // The button over a plain file (#703): that file, as a file.
    let direct = m.direct && src.is_some();
    Ok(mdm_ipc::Command {
        video_direct: direct,
        // The type the plain file's server said when the tab loaded it (#800).
        mime: m.mime.clone().filter(|t| direct && !t.trim().is_empty()),
        video_page: Some(src.unwrap_or_else(|| m.url.clone())),
        video_title: m.title.clone().filter(|t| !t.trim().is_empty()),
        video_part_from: m.part.filter(|_| !direct),
        referer,
        origin,
        cookies: m.cookies.clone().filter(|c| !c.is_empty()),
        cookie_jar: m.cookie_jar.clone(),
        user_agent: m.user_agent.clone(),
        private: m.private,
        ..Default::default()
    })
}

/// Which of the quality menu's messages: what an answer that isn't the app's means depends on
/// it ([`menu_answer`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAsk {
    Lookup,
    Poll,
    Pick,
}

/// The quality menu's message `m` is, if it is one.
pub fn menu_ask(m: &Message) -> Option<MenuAsk> {
    if m.video_lookup.is_some() {
        Some(MenuAsk::Lookup)
    } else if m.video_poll.is_some() {
        Some(MenuAsk::Poll)
    } else if m.video_pick.is_some() {
        Some(MenuAsk::Pick)
    } else {
        None
    }
}

/// The longest page title passed on (the extension cuts it there too).
pub const TITLE_MAX: usize = 300;
/// The longest look-up token taken (the app's are 64 hex digits).
pub const TOKEN_MAX: usize = 128;

/// The app's command for one of the quality menu's messages, or, without asking the app, its
/// answer's state: `use-window` for a page not on the web (or a choice without a token), `off`
/// where the button is off (Options' rules, as `panel` asks), `gone` for a question without a
/// token. Each command says `startup` too: an older app, which knows none of them, takes it for
/// its startup entry's and opens nothing (a bare command would bring its window up).
pub fn menu_command(
    ask: MenuAsk,
    m: &Message,
    rules: &mdm_ipc::capture::CaptureRules,
    browser: &str,
) -> Result<mdm_ipc::Command, &'static str> {
    use mdm_ipc::api::lookup;
    let token =
        |t: &str| Some(t.trim().to_owned()).filter(|t| !t.is_empty() && t.len() <= TOKEN_MAX);
    let store = |s: &Option<String>| s.clone().filter(|s| !s.trim().is_empty());
    let cmd = match ask {
        MenuAsk::Lookup => {
            let l = m.video_lookup.as_ref().ok_or(lookup::USE_WINDOW)?;
            let web = |s: &str| s.starts_with("http://") || s.starts_with("https://");
            if !web(&l.page) {
                return Err(lookup::USE_WINDOW);
            }
            if !rules.panel_on(&l.page, l.referrer.as_deref(), browser) {
                return Err(lookup::OFF);
            }
            // As the button's click (`video_command`): the video clicked, its own file when
            // there is one, fetched as from its page, with the page's title (a video yt-dlp
            // knows only by its address is named by it, #345).
            let src = l.src.clone().filter(|s| web(s));
            let referer = match &src {
                Some(s) => m.fetched_with.referer(Some(s), &l.page),
                None => l.referrer.clone().filter(|r| !r.is_empty()),
            };
            let origin = m.fetched_with.origin(src.as_deref());
            let title = l
                .title
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(|t| t.chars().take(TITLE_MAX).collect());
            mdm_ipc::Command {
                video_lookup: Some(mdm_ipc::VideoLookup {
                    address: src.unwrap_or_else(|| l.page.clone()),
                    title,
                    store_id: store(&l.store_id),
                }),
                // The page it was picked on (#607): a stream's address is often signed for each
                // load of it, so the app knows the same video picked again by its page.
                page_url: Some(l.page.clone()).filter(|p| p.len() <= PAGE_MAX),
                referer,
                origin,
                cookies: m.cookies.clone().filter(|c| !c.is_empty()),
                cookie_jar: m.cookie_jar.clone(),
                user_agent: m.user_agent.clone(),
                private: m.private,
                ..Default::default()
            }
        }
        MenuAsk::Poll => {
            let p = m.video_poll.as_ref().ok_or(lookup::GONE)?;
            mdm_ipc::Command {
                video_poll: Some(token(&p.token).ok_or(lookup::GONE)?),
                ..Default::default()
            }
        }
        MenuAsk::Pick => {
            let p = m.video_pick.as_ref().ok_or(lookup::USE_WINDOW)?;
            mdm_ipc::Command {
                video_pick: Some(mdm_ipc::VideoPick {
                    token: token(&p.token).ok_or(lookup::USE_WINDOW)?,
                    choice: p.choice,
                    store_id: store(&p.store_id),
                }),
                private: m.private,
                ..Default::default()
            }
        }
    };
    Ok(mdm_ipc::Command {
        startup: true,
        ..cmd
    })
}

/// How long a question about a look-up waits here while it runs, asking the app again every
/// [`POLL_EVERY`]: the browser then asks about once every 1.5 s while yt-dlp works (a host
/// started for each question), and hears of the answer within a tenth of a second of it.
pub const POLL_WAIT: Duration = Duration::from_millis(1500);
pub const POLL_EVERY: Duration = Duration::from_millis(100);

/// `ask`'s answer once it is no longer `pending`, asked again every `every`, for `wait` at most
/// (then `pending` as it is).
pub fn until_settled(
    ask: impl FnMut() -> mdm_ipc::api::VideoLookupAnswer,
    wait: Duration,
    every: Duration,
) -> mdm_ipc::api::VideoLookupAnswer {
    let start = std::time::Instant::now();
    until_settled_on(ask, wait, every, || start.elapsed(), std::thread::sleep)
}

/// [`until_settled`] on any clock: `elapsed` is the time since the first question, `sleep`
/// waits. The tests run it on a clock of their own, so how often it asks doesn't depend on how
/// busy the machine is (a loaded CI runner oversleeps and asks less often).
pub fn until_settled_on(
    mut ask: impl FnMut() -> mdm_ipc::api::VideoLookupAnswer,
    wait: Duration,
    every: Duration,
    elapsed: impl Fn() -> Duration,
    mut sleep: impl FnMut(Duration),
) -> mdm_ipc::api::VideoLookupAnswer {
    loop {
        let answer = ask();
        if answer.state != mdm_ipc::api::lookup::PENDING || elapsed() + every > wait {
            return answer;
        }
        sleep(every);
    }
}

/// The app's answer to the quality menu's `ask` (`token`: the look-up a question is about), or
/// what its absence means. No app running, no answer, a refusal (`denied`, `gone`,
/// `too-large`), or `ok` (an older app, which knows no quality menu): a look-up or a choice is
/// left to the Download video window (`use-window`). `timeout` is different: the app's port
/// says it only after handing the command over (`mdm_ipc`'s server queues it, then waits for
/// the answer), so the app has it and will act on it. A choice is then `sent` (downloading
/// soon; the Download video window would download it twice), a look-up `busy` (its yt-dlp is
/// running; another window would start another), and a question `pending` again. Anything
/// else a question gets is `gone`.
pub fn menu_answer(
    ask: MenuAsk,
    got: Result<String, mdm_ipc::SendError>,
    token: &str,
) -> mdm_ipc::api::VideoLookupAnswer {
    use mdm_ipc::api::{VideoLookupAnswer, lookup};
    if let Ok(line) = &got
        && let Ok(answer) = serde_json::from_str::<VideoLookupAnswer>(line)
        && !answer.state.is_empty()
    {
        return answer;
    }
    let timeout = matches!(&got, Ok(l) if l.trim() == "timeout");
    match ask {
        MenuAsk::Poll if timeout => VideoLookupAnswer::pending(token),
        MenuAsk::Poll => VideoLookupAnswer::of(lookup::GONE),
        MenuAsk::Pick if timeout => VideoLookupAnswer::of(lookup::SENT),
        MenuAsk::Lookup if timeout => VideoLookupAnswer::of(lookup::BUSY),
        MenuAsk::Lookup | MenuAsk::Pick => VideoLookupAnswer::of(lookup::USE_WINDOW),
    }
}

/// The longest page address taken from the browser (#607): the most the extension sends.
pub const PAGE_MAX: usize = 8192;

/// The answer to `panel` (may the download button show over videos on page `m.url`, a frame of
/// `m.referrer`'s?): Options' rules for `browser`, and the button's size when it may.
pub fn panel_reply(m: &Message, rules: &mdm_ipc::capture::CaptureRules, browser: &str) -> Reply {
    let ok = rules.panel_on(&m.url, m.referrer.as_deref(), browser);
    let scale = mdm_ipc::capture::clean_video_panel_scale(rules.video_panel_scale);
    Reply {
        ok,
        compact: ok.then_some(rules.video_panel_compact),
        full: ok.then_some(rules.video_panel_full),
        scale: (ok && scale != 100).then_some(scale),
        ..Default::default()
    }
}

/// The app's command for one of the download button's own requests, if `m` is one: keep the
/// button off a site (`hideSite`), show it there again (`showSite`), the main window with a
/// download of an address selected (`showDownload`), or Options where the button is set up
/// (`openOptions`).
pub fn button_command(m: &Message) -> Option<mdm_ipc::Command> {
    let hide = m
        .hide_site
        .as_deref()
        .map(str::trim)
        .filter(|h| !h.is_empty());
    let show_site = m
        .show_site
        .as_deref()
        .map(str::trim)
        .filter(|h| !h.is_empty());
    let show_download = m
        .show_download
        .as_deref()
        .map(str::trim)
        .filter(|a| a.starts_with("http://") || a.starts_with("https://"));
    if let Some(host) = hide {
        Some(mdm_ipc::Command {
            panel_hide_site: Some(host.to_owned()),
            ..Default::default()
        })
    } else if let Some(host) = show_site {
        Some(mdm_ipc::Command {
            panel_show_site: Some(host.to_owned()),
            ..Default::default()
        })
    } else if let Some(address) = show_download {
        Some(mdm_ipc::Command {
            show_download: Some(address.to_owned()),
            ..Default::default()
        })
    } else if m.open_options {
        let page = match m.page.as_deref() {
            Some("general") => "options:general",
            _ => "options:panels",
        };
        Some(mdm_ipc::Command {
            show: Some(page.into()),
            ..Default::default()
        })
    } else {
        None
    }
}

/// One of the quality menu's messages answered: its command asked of the app by `ask_app` (the
/// host: over mdm-ipc, the running app only; the phone's browser: the app's own channel), a
/// question about a running look-up asked again until it settles or [`POLL_WAIT`] passes.
/// With the reply, the look-up's address when the message was a look-up (for MDM's log).
pub fn quality_answer(
    ask: MenuAsk,
    m: &Message,
    rules: &mdm_ipc::capture::CaptureRules,
    browser: &str,
    ask_app: impl Fn(&mdm_ipc::Command) -> Result<String, mdm_ipc::SendError>,
) -> (Reply, Option<String>) {
    let cmd = match menu_command(ask, m, rules, browser) {
        Ok(cmd) => cmd,
        Err(state) => {
            return (
                Reply::lookup(mdm_ipc::api::VideoLookupAnswer::of(state)),
                None,
            );
        }
    };
    let token = cmd.video_poll.clone().unwrap_or_default();
    let ask_once = || menu_answer(ask, ask_app(&cmd), &token);
    let answer = match ask {
        MenuAsk::Poll => until_settled(ask_once, POLL_WAIT, POLL_EVERY),
        MenuAsk::Lookup | MenuAsk::Pick => ask_once(),
    };
    let looked_up = cmd.video_lookup.as_ref().map(|l| l.address.clone());
    (Reply::lookup(answer), looked_up)
}
