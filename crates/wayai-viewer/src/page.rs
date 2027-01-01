//! The viewer page: the live screen, plus a canvas for annotating it. Drawing freezes the
//! picture on the frame being annotated until the batch is sent or cleared. The laser
//! pointer is only for people watching; it is never sent. A side panel lists sent batches
//! with the agent's replies and whether it has read and resolved them.
//!
//! The Drive button hands the person the controls: while it is on, the pointer, wheel and
//! keys over the screen are sent to the app over the WebSocket (messages in
//! `drive_message`), annotating is off, and touch stays view-only. Servers with Drive
//! disabled get the page without the button.
//!
//! Next to Drive, **Fit** and **Auto-fit** ask the server to give the visible app the size
//! of the space the screen has in this page (`{"t":"resize",...}`, see `drive_message`):
//! the stage's CSS size times `devicePixelRatio`, rounded down to even sides and kept within
//! 320x200..=3840x2160. Fit does it once; Auto-fit (opt-in per viewing session) does it
//! about 300 ms after the stage's size last changed, and only when the size differs from the
//! screen's. They sit inside the `drive` markers, because resizing needs the same right as
//! driving: pages without Drive (`--no-drive`, `drive=0`) and the bare page have neither.
//! The screen image itself is scaled to fill the stage at its aspect ratio, up as well as
//! down, so a viewer that cannot resize still uses its space.
//!
//! `/view?drive=0` is a display option of the same kind as `bare=1`: the normal page without the
//! Drive button and its banner ([`wants_drive_hidden`]). It is for a host that knows the person
//! may not drive (composer's proxy asks for it for paired devices). It controls nothing: whether
//! driving is possible stays with `--no-drive` on this server, and with whatever sits in front of
//! the WebSocket (composer's proxy drops a device's messages).
//!
//! Every URL the page uses is built from its own location (`base` in the script): the page
//! served at `<prefix>/view` talks to `<prefix>/view/ws`, `<prefix>/view/annotations` and
//! `<prefix>/view/text/<seq>`, so it works behind any path prefix without the server knowing
//! it. (`/view/` with a trailing slash is not a route; the script strips one anyway.)
//!
//! `/view?bare=1` is a display mode: [`bare`] is a page with only the screen. Its script has
//! no code that sends anything. It is a convenience for embedding the picture, not an access
//! control. An embedding host reads the frame size from `window.wayaiBare.frame` (and the
//! `wayai-frame` event) and picks the fit with `window.wayaiBare.setFit("contain" |
//! "fill-height")`; the page zooms and pans by touch, pointer and wheel on its own. The contract
//! is written out at the top of the bare page's script.

/// Multi-session viewer HTML, with the session switcher enabled.
#[must_use]
pub fn sessions_html(drive: bool) -> String {
    html(drive).replace("/*MULTI_SESSION*/false", "true")
}

/// The page. With `drive` false the Drive button is left out.
pub fn html(drive: bool) -> String {
    let template = if drive {
        TEMPLATE.to_owned()
    } else {
        without_drive(TEMPLATE)
    };
    template
        .replace("{{CSS}}", include_str!("../assets/viewer.css"))
        .replace(
            "{{JS}}",
            concat!(
                include_str!("../assets/viewer.js"),
                include_str!("../assets/annotations.js"),
                include_str!("../assets/drive.js"),
                include_str!("../assets/layout.js"),
                include_str!("../assets/sessions.js"),
            ),
        )
}

/// Whether a request's query string asks for the page without Drive (`drive=0`). A display
/// option only; see the module docs.
pub fn wants_drive_hidden(query: Option<&str>) -> bool {
    query.is_some_and(|query| query.split('&').any(|pair| pair == "drive=0"))
}

/// The bare page: only the live screen, filling the window.
pub fn bare() -> &'static str {
    BARE
}

/// Whether a request's query string asks for the bare page (`bare=1`).
pub fn wants_bare(query: Option<&str>) -> bool {
    query.is_some_and(|query| query.split('&').any(|pair| pair == "bare=1"))
}

/// `template` without what sits between the `drive` markers.
fn without_drive(template: &str) -> String {
    let mut page = String::new();
    let mut rest = template;
    while let Some(start) = rest.find("<!--drive-->") {
        page.push_str(&rest[..start]);
        rest = match rest[start..].find("<!--/drive-->") {
            Some(end) => &rest[start + end + "<!--/drive-->".len()..],
            None => "",
        };
    }
    page.push_str(rest);
    page
}

const TEMPLATE: &str = include_str!("../assets/viewer.html");
const BARE: &str = include_str!("../assets/bare.html");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_drive_button_is_only_on_pages_with_drive() {
        assert!(html(true).contains(r#"id="drive""#));
        let off = html(false);
        assert!(!off.contains(r#"id="drive""#));
        assert!(!off.contains(r#"id="driveBanner""#));
        assert!(html(true).contains(r#"id="driveBanner""#));
        assert!(off.contains(r#"id="textToggle""#), "the rest stays");
        assert!(off.contains("${base}/ws"));
    }

    #[test]
    fn the_fit_controls_are_only_on_pages_with_drive() {
        let on = html(true);
        assert!(on.contains(r#"id="fit""#) && on.contains(r#"id="autoFit""#));
        assert!(on.contains(r#"t: "resize""#));
        let off = html(false);
        assert!(!off.contains(r#"id="fit""#) && !off.contains(r#"id="autoFit""#));
        assert!(
            !bare().contains(r#"t: "resize""#),
            "the bare page sends nothing"
        );
        assert!(!bare().contains("autoFit"));
    }

    /// Strings that make a URL root-absolute in an attribute or a script.
    const ROOT_ABSOLUTE: [&str; 8] = [
        "\"/",
        "'/",
        "`/",
        "location.host",
        "(\"/",
        "=/",
        "=\"//",
        "://",
    ];

    #[test]
    fn no_url_starts_at_the_site_root() {
        for page in [html(true), html(false), bare().to_owned()] {
            for pattern in ROOT_ABSOLUTE {
                assert!(!page.contains(pattern), "page contains {pattern:?}");
            }
        }
    }

    #[test]
    fn only_drive_0_hides_drive() {
        assert!(wants_drive_hidden(Some("drive=0")));
        assert!(wants_drive_hidden(Some("x=y&drive=0&bare=0")));
        assert!(!wants_drive_hidden(None));
        assert!(!wants_drive_hidden(Some("drive=1")));
        assert!(!wants_drive_hidden(Some("nodrive=0")));
        // Hiding it is the only difference from the normal page.
        assert!(html(true).len() > html(false).len());
    }

    #[test]
    fn only_bare_1_asks_for_the_bare_page() {
        assert!(wants_bare(Some("bare=1")));
        assert!(wants_bare(Some("x=y&bare=1")));
        assert!(!wants_bare(None));
        assert!(!wants_bare(Some("bare=0")));
        assert!(!wants_bare(Some("notbare=1")));
    }

    #[test]
    fn the_bare_page_has_only_the_screen() {
        let page = bare();
        for absent in [
            "<header",
            "<canvas",
            "<button",
            "id=\"notes\"",
            "id=\"drive",
            "textToggle",
            "fetch(",
            ".send(",
            "setInterval",
            "localStorage",
        ] {
            assert!(!page.contains(absent), "bare page contains {absent:?}");
        }
        assert!(page.contains("${base}/ws${location.search}"));
    }

    #[test]
    fn the_bare_page_offers_the_host_the_frame_size_and_the_fit() {
        let page = bare();
        for hook in [
            "window.wayaiBare = host",
            "const host = { frame: null, setFit }",
            "new CustomEvent(\"wayai-frame\"",
            "const FITS = [\"contain\", \"fill-height\"]",
            "function fitScale(",
            "function zoomAbout(",
            "function toggleNative(",
            "\"pointerdown\"",
            "\"wheel\"",
        ] {
            assert!(page.contains(hook), "bare page lacks {hook:?}");
        }
        assert!(
            !bare().contains("\"drive\""),
            "no Drive code on the bare page"
        );
    }
}
