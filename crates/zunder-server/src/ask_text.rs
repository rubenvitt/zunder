//! Readable text of a structured question ([`Ask`]): the Markdown body of the
//! question comment and the default one-line summary (`ask_summary`).
//!
//! The body is what every client without a form shows; the draft of an
//! approval stays in `ask.document` and is not repeated here.

use zunder_core::ask::{Ask, AskKind, AskQuestion};
use zunder_core::model::MAX_ASK_SUMMARY_CHARS;

/// The Markdown body of the question comment: the background, the draft of an
/// approval with its decisions and notes, then the questions numbered with
/// their options (the recommended one marked „(empfohlen)“).
pub fn ask_markdown(ask: &Ask) -> String {
    let mut blocks: Vec<String> = Vec::new();
    if let Some(context) = ask.context.as_deref().map(str::trim) {
        if !context.is_empty() {
            blocks.push(context.to_owned());
        }
    }
    if let Some(document) = &ask.document {
        let label = match ask.kind {
            AskKind::Approval => "Entwurf zur Freigabe",
            AskKind::Questions => "Dokument",
        };
        let mut lines = vec![format!("**{label}:** {}", document.title.trim())];
        if let Some(url) = &document.url {
            lines.push(format!("Link: {url}"));
        }
        blocks.push(lines.join("\n"));
    }
    if !ask.decisions.is_empty() {
        let items = ask.decisions.iter().map(|d| d.text.trim());
        blocks.push(list("**Entscheidungen:**", items));
    }
    if !ask.notes.is_empty() {
        let items = ask.notes.iter().map(|n| n.trim());
        blocks.push(list("**Hinweise:**", items));
    }
    for (i, question) in ask.questions.iter().enumerate() {
        blocks.push(question_markdown(i + 1, question));
    }
    blocks.join("\n\n")
}

fn list<'a>(title: &str, items: impl Iterator<Item = &'a str>) -> String {
    let mut lines = vec![title.to_owned()];
    lines.extend(items.map(|item| format!("- {item}")));
    lines.join("\n")
}

fn question_markdown(n: usize, q: &AskQuestion) -> String {
    let question = q.question.trim();
    let mut head = match q.header.as_deref().map(str::trim) {
        Some(header) if !header.is_empty() => format!("**{n}. {header}:** {question}"),
        _ => format!("**{n}. {question}**"),
    };
    if q.multi {
        head.push_str(" (mehrere möglich)");
    }
    let mut lines = vec![head];
    for (i, option) in q.options.iter().enumerate() {
        let mut line = format!("- {}", option.label.trim());
        if q.recommended == Some(i) {
            line.push_str(" (empfohlen)");
        }
        if let Some(description) = option.description.as_deref().map(str::trim) {
            if !description.is_empty() {
                line.push_str(" – ");
                line.push_str(description);
            }
        }
        lines.push(line);
    }
    lines.join("\n")
}

/// The summary when the agent gives none: the first question, for an
/// approval „Entwurf freigeben: <title>“; one line, cut to
/// [`MAX_ASK_SUMMARY_CHARS`] with „…“.
pub fn default_summary(ask: &Ask) -> String {
    let text = match (&ask.document, ask.kind) {
        (Some(document), AskKind::Approval) => format!("Entwurf freigeben: {}", document.title),
        _ => ask
            .questions
            .first()
            .map(|q| q.question.clone())
            .unwrap_or_default(),
    };
    one_line(&text, MAX_ASK_SUMMARY_CHARS)
}

/// `text` on one line (whitespace runs collapse to a space), cut to `max`
/// characters with „…“.
fn one_line(text: &str, max: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= max {
        return line;
    }
    let mut cut: String = line.chars().take(max - 1).collect();
    cut.truncate(cut.trim_end().len());
    cut.push('…');
    cut
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ask(v: serde_json::Value) -> Ask {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn questions_with_context() {
        let a = ask(json!({
            "context": "Der Cache ist langsam.",
            "questions": [
                {"header": "Backend", "question": "Welches Backend für den Cache?",
                 "options": [{"label": "SQLite", "description": "liegt schon im Projekt"},
                             {"label": "Postgres", "description": "skaliert, braucht Container"}],
                 "recommended": 0},
                {"question": "Alte Einträge migrieren?",
                 "options": [{"label": "Ja"}, {"label": "Nein"}], "multi": true},
            ],
        }));
        assert_eq!(
            ask_markdown(&a),
            "Der Cache ist langsam.\n\n\
             **1. Backend:** Welches Backend für den Cache?\n\
             - SQLite (empfohlen) – liegt schon im Projekt\n\
             - Postgres – skaliert, braucht Container\n\n\
             **2. Alte Einträge migrieren?** (mehrere möglich)\n\
             - Ja\n\
             - Nein"
        );
        assert_eq!(default_summary(&a), "Welches Backend für den Cache?");
    }

    #[test]
    fn approval_without_the_draft() {
        let a = ask(json!({
            "kind": "approval",
            "context": "  ",
            "document": {"title": "ADR-0129", "markdown": "# GEHEIM", "url": "https://x.de/adr"},
            "decisions": [{"text": "Ablehnung wird gemerkt"}, {"text": "Je Server fragen"}],
            "notes": ["HUEL-02 läuft schon."],
            "questions": [{"question": "Gleich mergen?", "options": [{"label": "Ja"}, {"label": "Nein"}]}],
        }));
        let body = ask_markdown(&a);
        assert_eq!(
            body,
            "**Entwurf zur Freigabe:** ADR-0129\n\
             Link: https://x.de/adr\n\n\
             **Entscheidungen:**\n\
             - Ablehnung wird gemerkt\n\
             - Je Server fragen\n\n\
             **Hinweise:**\n\
             - HUEL-02 läuft schon.\n\n\
             **1. Gleich mergen?**\n\
             - Ja\n\
             - Nein"
        );
        assert!(!body.contains("GEHEIM"));
        assert_eq!(default_summary(&a), "Entwurf freigeben: ADR-0129");
    }

    #[test]
    fn summary_is_one_short_line() {
        let a = ask(json!({"questions": [{
            "question": format!("Erste Zeile\n  zweite {}", "ä".repeat(200)),
            "options": [{"label": "A"}, {"label": "B"}]}]}));
        let summary = default_summary(&a);
        assert_eq!(summary.chars().count(), MAX_ASK_SUMMARY_CHARS);
        assert!(summary.starts_with("Erste Zeile zweite ää"), "{summary}");
        assert!(summary.ends_with("ä…"), "{summary}");

        let exact = "a".repeat(MAX_ASK_SUMMARY_CHARS);
        assert_eq!(one_line(&exact, MAX_ASK_SUMMARY_CHARS), exact);
        // No blank before the ellipsis.
        let spaced = format!("{} b", "a".repeat(MAX_ASK_SUMMARY_CHARS - 2));
        assert_eq!(
            one_line(&format!("{spaced}cdef"), MAX_ASK_SUMMARY_CHARS),
            format!("{}…", "a".repeat(MAX_ASK_SUMMARY_CHARS - 2))
        );

        let long = ask(
            json!({"kind": "approval", "document": {"title": "T".repeat(120), "url": "https://x.de"}}),
        );
        let summary = default_summary(&long);
        assert_eq!(summary.chars().count(), MAX_ASK_SUMMARY_CHARS);
        assert!(summary.starts_with("Entwurf freigeben: T"));
        assert!(summary.ends_with("T…"));
    }
}
