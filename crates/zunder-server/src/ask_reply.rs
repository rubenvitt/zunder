//! The owner's answer to a structured question ([`Ask`]) sent through MCP
//! (`answer_question`, called only by the task card in MCP Apps hosts,
//! ZUN-75): shaping the input against the question and the readable
//! Markdown of the answer comment.
//!
//! Mirrors `web/src/sync/ask-form.ts` (`buildAnswers`, `answerMarkdown`), so
//! an answer from the card reads the same as one from the web UI.

use zunder_core::ask::{
    validate_answers, Answers, Ask, AskKind, DecisionAnswer, QuestionAnswer, Verdict,
};

/// What the card sends: one entry per question (in order), for an approval
/// the decisions (missing ones count as accepted) and the verdict.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reply {
    pub answers: Vec<QuestionAnswer>,
    pub verdict: Option<Verdict>,
    pub decisions: Vec<DecisionAnswer>,
    pub note: Option<String>,
}

fn trimmed(s: Option<&str>) -> Option<String> {
    s.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// The `answers` value for `reply` against `ask`, or a German reason why it
/// does not answer the question.
pub fn shape(ask_comment_id: &str, ask: &Ask, reply: &Reply) -> Result<Answers, String> {
    let n = ask.questions.len();
    if reply.answers.len() != n {
        return Err(match n {
            0 => "Diese Rückfrage hat keine Fragen; „answers“ leer lassen.".to_owned(),
            1 => "Die Rückfrage hat eine Frage: genau eine Antwort angeben.".to_owned(),
            n => format!("Die Rückfrage hat {n} Fragen: je Frage eine Antwort angeben."),
        });
    }
    let mut answers = Vec::with_capacity(n);
    for (i, (q, r)) in ask.questions.iter().zip(&reply.answers).enumerate() {
        let what = format!("Frage {}", i + 1);
        if let Some(unknown) = r
            .selected
            .iter()
            .find(|s| !q.options.iter().any(|o| &o.label == *s))
        {
            return Err(format!("{what}: „{unknown}“ ist keine der Optionen."));
        }
        // In the order of the options, like the web form.
        let selected: Vec<String> = q
            .options
            .iter()
            .map(|o| o.label.clone())
            .filter(|l| r.selected.contains(l))
            .collect();
        if !q.multi && selected.len() > 1 {
            return Err(format!("{what}: nur eine Option wählbar."));
        }
        let other = trimmed(r.other.as_deref());
        if selected.is_empty() && other.is_none() {
            return Err(format!(
                "{what}: eine Option wählen oder eine eigene Antwort schreiben."
            ));
        }
        answers.push(QuestionAnswer { selected, other });
    }

    if reply.decisions.len() > ask.decisions.len() {
        return Err(format!(
            "Die Rückfrage hat {} Entscheidungen, nicht {}.",
            ask.decisions.len(),
            reply.decisions.len()
        ));
    }
    let decisions: Vec<DecisionAnswer> = (0..ask.decisions.len())
        .map(|i| match reply.decisions.get(i) {
            Some(d) if !d.ok => DecisionAnswer {
                ok: false,
                note: trimmed(d.note.as_deref()),
            },
            _ => DecisionAnswer {
                ok: true,
                note: None,
            },
        })
        .collect();
    if let Some(i) = decisions.iter().position(|d| !d.ok && d.note.is_none()) {
        return Err(format!(
            "Entscheidung {}: bei „passt nicht“ sagen, was sich ändern soll.",
            i + 1
        ));
    }
    let note = trimmed(reply.note.as_deref());

    let verdict = match ask.kind {
        AskKind::Questions => {
            if reply.verdict.is_some() {
                return Err("„verdict“ gibt es nur bei einer Freigabe.".into());
            }
            None
        }
        AskKind::Approval => {
            let rejected = decisions.iter().any(|d| !d.ok);
            let verdict = reply.verdict.unwrap_or(if rejected {
                Verdict::Changes
            } else {
                Verdict::Approved
            });
            if verdict == Verdict::Approved && rejected {
                return Err(
                    "Freigeben geht nur, wenn alle Entscheidungen passen; sonst Änderungen anfordern."
                        .into(),
                );
            }
            if verdict == Verdict::Changes && !rejected && note.is_none() {
                return Err(
                    "Änderungen anfordern: eine Entscheidung ablehnen oder in einer Anmerkung sagen, was sich ändern soll."
                        .into(),
                );
            }
            Some(verdict)
        }
    };

    let answers = Answers {
        ask_comment_id: ask_comment_id.to_owned(),
        answers,
        verdict,
        decisions,
        note,
    };
    let value = serde_json::to_value(&answers).map_err(|e| e.to_string())?;
    validate_answers(&value)?;
    Ok(answers)
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(
            c,
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '|' | '~'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Escaped on one line: a line break of the agent must not end the bold run
/// or the list entry.
fn flat(s: &str) -> String {
    escape(&s.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Escaped, with continuation lines indented so that they belong to their
/// entry.
fn text(s: &str) -> String {
    escape(s).replace("\r\n", "\n").replace('\n', "\n  ")
}

/// Readable Markdown of the answer (the comment body), one entry per line.
pub fn markdown(ask: &Ask, a: &Answers) -> String {
    let mut blocks: Vec<String> = Vec::new();
    let lines: Vec<String> = ask
        .questions
        .iter()
        .enumerate()
        .map(|(i, q)| {
            let mut parts: Vec<String> = Vec::new();
            if let Some(r) = a.answers.get(i) {
                if !r.selected.is_empty() {
                    parts.push(
                        r.selected
                            .iter()
                            .map(|s| flat(s))
                            .collect::<Vec<_>>()
                            .join(", "),
                    );
                }
                if let Some(other) = r.other.as_deref().map(str::trim).filter(|o| !o.is_empty()) {
                    parts.push(text(other));
                }
            }
            let head = q.header.as_deref().unwrap_or(&q.question);
            format!("**{}:** {}", flat(head), parts.join(" — "))
        })
        .collect();
    if !lines.is_empty() {
        blocks.push(lines.join("\n"));
    }
    if let Some(verdict) = a.verdict {
        let mut head = vec![match verdict {
            Verdict::Approved => "**Freigegeben**".to_owned(),
            Verdict::Changes => "**Änderungen angefordert**".to_owned(),
        }];
        for (i, dec) in ask.decisions.iter().enumerate() {
            if let Some(r) = a.decisions.get(i).filter(|r| !r.ok) {
                head.push(format!(
                    "- {} → {}",
                    flat(&dec.text),
                    text(r.note.as_deref().unwrap_or("").trim())
                ));
            }
        }
        blocks.push(head.join("\n"));
    }
    if let Some(note) = a.note.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        blocks.push(text(note));
    }
    blocks.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const CID: &str = "c0mment00000000000000001";

    fn ask(v: serde_json::Value) -> Ask {
        serde_json::from_value(v).unwrap()
    }

    fn questions() -> Ask {
        ask(json!({"questions": [
            {"header": "Backend", "question": "Welches Backend?",
             "options": [{"label": "SQLite"}, {"label": "Postgres"}], "recommended": 0},
            {"question": "Was migrieren?", "multi": true,
             "options": [{"label": "Aufgaben"}, {"label": "Kommentare"}, {"label": "Ziele"}]},
        ]}))
    }

    fn qa(selected: &[&str], other: Option<&str>) -> QuestionAnswer {
        QuestionAnswer {
            selected: selected.iter().map(|s| s.to_string()).collect(),
            other: other.map(str::to_owned),
        }
    }

    #[test]
    fn shapes_answers_in_option_order() {
        let reply = Reply {
            answers: vec![
                qa(&["Postgres"], Some("  ")),
                qa(&["Ziele", "Aufgaben"], Some(" nur aktive ")),
            ],
            note: Some("  ".into()),
            ..Reply::default()
        };
        let a = shape(CID, &questions(), &reply).unwrap();
        assert_eq!(a.answers[0], qa(&["Postgres"], None));
        assert_eq!(a.answers[1], qa(&["Aufgaben", "Ziele"], Some("nur aktive")));
        assert_eq!(a.verdict, None);
        assert_eq!(a.note, None);
        assert_eq!(
            markdown(&questions(), &a),
            "**Backend:** Postgres\n**Was migrieren?:** Aufgaben, Ziele — nur aktive"
        );
    }

    #[test]
    fn refuses_what_does_not_answer() {
        let q = questions();
        let one = Reply {
            answers: vec![qa(&["SQLite"], None)],
            ..Reply::default()
        };
        assert!(shape(CID, &q, &one).unwrap_err().contains("2 Fragen"));
        let unknown = Reply {
            answers: vec![qa(&["MySQL"], None), qa(&["Ziele"], None)],
            ..Reply::default()
        };
        assert!(shape(CID, &q, &unknown).unwrap_err().contains("„MySQL“"));
        let two = Reply {
            answers: vec![qa(&["SQLite", "Postgres"], None), qa(&["Ziele"], None)],
            ..Reply::default()
        };
        assert!(shape(CID, &q, &two)
            .unwrap_err()
            .contains("nur eine Option"));
        let empty = Reply {
            answers: vec![qa(&[], Some(" ")), qa(&["Ziele"], None)],
            ..Reply::default()
        };
        assert!(shape(CID, &q, &empty)
            .unwrap_err()
            .contains("eigene Antwort"));
        let verdict = Reply {
            answers: vec![qa(&["SQLite"], None), qa(&["Ziele"], None)],
            verdict: Some(Verdict::Approved),
            ..Reply::default()
        };
        assert!(shape(CID, &q, &verdict).unwrap_err().contains("Freigabe"));
        // An own answer alone is enough.
        let own = Reply {
            answers: vec![qa(&[], Some("MariaDB")), qa(&["Ziele"], None)],
            ..Reply::default()
        };
        assert!(shape(CID, &q, &own).is_ok());
    }

    fn approval() -> Ask {
        ask(json!({
            "kind": "approval",
            "document": {"title": "ADR-0129", "markdown": "# Entwurf"},
            "decisions": [{"text": "Ablehnung wird gemerkt"}, {"text": "Je Server fragen"}],
        }))
    }

    #[test]
    fn approval_verdicts() {
        let a = shape(CID, &approval(), &Reply::default()).unwrap();
        assert_eq!(a.verdict, Some(Verdict::Approved));
        assert_eq!(a.decisions.len(), 2);
        assert!(a.decisions.iter().all(|d| d.ok));
        assert_eq!(markdown(&approval(), &a), "**Freigegeben**");

        let changes = Reply {
            decisions: vec![
                DecisionAnswer {
                    ok: true,
                    note: Some("egal".into()),
                },
                DecisionAnswer {
                    ok: false,
                    note: Some("Je *Nutzer*\nfragen".into()),
                },
            ],
            ..Reply::default()
        };
        let a = shape(CID, &approval(), &changes).unwrap();
        assert_eq!(a.verdict, Some(Verdict::Changes));
        assert_eq!(
            a.decisions[0],
            DecisionAnswer {
                ok: true,
                note: None
            }
        );
        assert_eq!(
            markdown(&approval(), &a),
            "**Änderungen angefordert**\n- Je Server fragen → Je \\*Nutzer\\*\n  fragen"
        );

        let approve_rejected = Reply {
            verdict: Some(Verdict::Approved),
            ..changes.clone()
        };
        assert!(shape(CID, &approval(), &approve_rejected).is_err());
        let no_note = Reply {
            decisions: vec![DecisionAnswer {
                ok: false,
                note: Some(" ".into()),
            }],
            ..Reply::default()
        };
        assert!(shape(CID, &approval(), &no_note)
            .unwrap_err()
            .contains("Entscheidung 1"));
        let bare_changes = Reply {
            verdict: Some(Verdict::Changes),
            ..Reply::default()
        };
        assert!(shape(CID, &approval(), &bare_changes).is_err());
        let with_note = Reply {
            verdict: Some(Verdict::Changes),
            note: Some("Bitte kürzer.".into()),
            ..Reply::default()
        };
        let a = shape(CID, &approval(), &with_note).unwrap();
        assert_eq!(
            markdown(&approval(), &a),
            "**Änderungen angefordert**\n\nBitte kürzer."
        );
    }
}
