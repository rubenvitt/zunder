//! Fokus der Woche (VCP-166): the week's focus comes from Laterne, which
//! pushes it with the MCP tool `set_week_focus`; Heute shows it read-only
//! (`GET /api/week-focus`). One settings row (`week_focus`, JSON), one value
//! per account, every call overwrites it. Not a synchronized entity: it is
//! edited only in Laterne, and the app asks the server while it is online.

use serde::{Deserialize, Serialize};
use zunder_core::model::is_http_url;
use zunder_core::IsoWeek;

/// Settings key of the stored focus.
pub const WEEK_FOCUS_KEY: &str = "week_focus";
/// Longest focus text, in characters.
pub const MAX_WEEK_FOCUS_CHARS: usize = 500;
/// Longest link, in characters.
pub const MAX_WEEK_FOCUS_URL_CHARS: usize = 2000;

/// The stored focus (also the answer of `GET /api/week-focus`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeekFocus {
    /// ISO week `JJJJ-Www`.
    pub week: String,
    pub text: String,
    /// http(s) link, e.g. to the week in Laterne.
    pub url: Option<String>,
    /// When it was set (RFC 3339, UTC).
    pub updated_at: String,
}

/// A validated `set_week_focus` call: `text: None` removes the focus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeekFocusUpdate {
    pub week: IsoWeek,
    pub text: Option<String>,
    pub url: Option<String>,
}

impl WeekFocusUpdate {
    /// Checks the raw values; errors are German messages for the caller.
    pub fn parse(week: &str, text: Option<&str>, url: Option<&str>) -> Result<Self, String> {
        let week = IsoWeek::parse(week.trim()).ok_or_else(|| {
            "„week“ muss eine ISO-Woche JJJJ-Www sein, z. B. 2026-W52.".to_string()
        })?;
        let text = text.map(str::trim).filter(|t| !t.is_empty());
        if let Some(t) = text {
            if t.chars().count() > MAX_WEEK_FOCUS_CHARS {
                return Err(format!(
                    "„text“ darf höchstens {MAX_WEEK_FOCUS_CHARS} Zeichen lang sein."
                ));
            }
        }
        let url = url.map(str::trim).filter(|u| !u.is_empty());
        if let Some(u) = url {
            if u.chars().count() > MAX_WEEK_FOCUS_URL_CHARS || !is_http_url(u) {
                return Err(format!(
                    "„url“ muss ein http- oder https-Link sein (höchstens {MAX_WEEK_FOCUS_URL_CHARS} Zeichen)."
                ));
            }
        }
        Ok(Self {
            week,
            text: text.map(str::to_owned),
            url: url.map(str::to_owned),
        })
    }

    /// The value to store, `None` to remove it.
    pub fn stored(&self, updated_at: String) -> Option<WeekFocus> {
        self.text.as_ref().map(|text| WeekFocus {
            week: self.week.to_string(),
            text: text.clone(),
            url: self.url.clone(),
            updated_at,
        })
    }
}

/// Reads the stored row; an unreadable value counts as none.
pub fn from_row(value: Option<&String>) -> Option<WeekFocus> {
    value.and_then(|v| serde_json::from_str(v).ok())
}

/// The focus if it belongs to `current`, else none.
pub fn for_week(focus: Option<WeekFocus>, current: IsoWeek) -> Option<WeekFocus> {
    focus.filter(|f| IsoWeek::parse(&f.week) == Some(current))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_and_empty_text_removes() {
        let u = WeekFocusUpdate::parse(" 2026-W52 ", Some("  Workshop halten "), None).unwrap();
        assert_eq!(u.week.to_string(), "2026-W52");
        assert_eq!(u.text.as_deref(), Some("Workshop halten"));
        assert!(WeekFocusUpdate::parse("2026-W52", Some("   "), None)
            .unwrap()
            .stored("t".into())
            .is_none());
        assert!(
            WeekFocusUpdate::parse("2026-W52", None, Some("https://x.test"))
                .unwrap()
                .stored("t".into())
                .is_none()
        );
    }

    #[test]
    fn rejects_bad_week_long_text_and_bad_url() {
        assert!(WeekFocusUpdate::parse("2026-52", Some("x"), None).is_err());
        assert!(WeekFocusUpdate::parse("2026-W54", Some("x"), None).is_err());
        let long = "ä".repeat(MAX_WEEK_FOCUS_CHARS + 1);
        assert!(WeekFocusUpdate::parse("2026-W52", Some(&long), None).is_err());
        let max = "ä".repeat(MAX_WEEK_FOCUS_CHARS);
        assert!(WeekFocusUpdate::parse("2026-W52", Some(&max), None).is_ok());
        for bad in [
            "javascript:alert(1)",
            "ftp://x.test",
            "laterne/woche",
            "mailto:a@b.de",
        ] {
            assert!(
                WeekFocusUpdate::parse("2026-W52", Some("x"), Some(bad)).is_err(),
                "{bad}"
            );
        }
        let ok = WeekFocusUpdate::parse(
            "2026-W52",
            Some("x"),
            Some("https://laterne.test/?woche=2026-W52"),
        )
        .unwrap();
        assert_eq!(
            ok.url.as_deref(),
            Some("https://laterne.test/?woche=2026-W52")
        );
    }

    #[test]
    fn only_the_current_week_is_shown() {
        let f = WeekFocusUpdate::parse("2026-W52", Some("x"), None)
            .unwrap()
            .stored("2026-12-23T08:00:00Z".into());
        let row = serde_json::to_string(&f).unwrap();
        let read = from_row(Some(&row));
        assert_eq!(read, f);
        let w52 = IsoWeek::parse("2026-W52").unwrap();
        let w53 = IsoWeek::parse("2026-W53").unwrap();
        assert!(for_week(read.clone(), w52).is_some());
        assert!(for_week(read, w53).is_none());
        assert_eq!(from_row(Some(&"kaputt".to_string())), None);
    }
}
