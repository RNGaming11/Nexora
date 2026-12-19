//! Developer options: a Settings section nothing in the window points to. Seven clicks on the
//! sidebar's "Launcher x.y.z" reveal this placeholder for the current development session.
//! The desktop launcher is local/offline only; this section contains no account or sign-in switch.
use super::*;

/// Clicks on the launcher's version that reveal the section.
const CLICKS: u8 = 7;

impl Launcher {
    /// A click on the sidebar's launcher version; the last one opens Settings on the section.
    pub(super) fn version_clicked(&mut self) {
        if self.dev_options {
            return;
        }
        self.dev_clicks += 1;
        if self.dev_clicks >= CLICKS {
            self.dev_options = true;
            self.go(Page::Settings);
        }
    }

    /// The hidden panel now points to the ordinary Account setting instead of duplicating it.
    pub(super) fn dev_options_section(&self, _cx: &mut Context<Self>) -> Option<Div> {
        if !self.dev_options {
            return None;
        }
        let t = self.theme;
        Some(
            div()
                .flex()
                .flex_col()
                .child(
                    section_title("Developer options", "terminal", &t)
                        .mt(px(20.))
                        .mb(px(12.)),
                )
                .child(index_row(
                    0,
                    "Offline single-player",
                    Some(
                        div()
                            .child("This launcher uses local player names and never requests Microsoft sign-in.")
                            .into_any_element(),
                    ),
                    None,
                    &t,
                )),
        )
    }
}
