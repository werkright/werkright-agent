//! Every sentence the agent shows to the person, in both languages.

use crate::account::locale;

pub struct Texts {
    pub thanks: &'static str,
    pub in_browser: &'static str,
    pub done: &'static str,
    pub cancel: &'static str,
    pub dry_run: &'static str,
    pub exactly_this: &'static str,
    pub approval_for: &'static str,
    pub looks_right: &'static str,
    pub approve: &'static str,
    pub decline: &'static str,
    pub site: &'static str,
    pub instructions: &'static str,
    pub step: &'static str,
    pub page: &'static str,
    pub kind: &'static str,
    pub message: &'static str,
    pub agent: &'static str,
    pub system: &'static str,
    pub report_for: &'static str,
    pub report_note: &'static str,
    pub report_send: &'static str,
    pub report_keep: &'static str,
}

pub fn texts() -> &'static Texts {
    if locale() == "de" { &DE } else { &EN }
}

const DE: Texts = Texts {
    thanks: "Danke. Du kannst diesen Tab schließen.",
    in_browser: "Mach das im Browserfenster von werkright, dann hier weiter.",
    done: "Erledigt, weiter",
    cancel: "Abbrechen",
    dry_run: "Probelauf, es wird nichts gesendet.",
    exactly_this: "Genau das wird gesendet, sobald du zustimmst.",
    approval_for: "Freigabe für",
    looks_right: "Passt so",
    approve: "Zustimmen und senden",
    decline: "Ablehnen",
    site: "Website",
    instructions: "Version der Anleitung",
    step: "Schritt",
    page: "Seite",
    kind: "Art des Fehlers",
    message: "Meldung",
    agent: "Version des Agents",
    system: "Betriebssystem",
    report_for: "Fehler melden bei",
    report_note: "Genau das geht an werkright, sobald du zustimmst. Deine Antworten und Dateien sind nicht dabei. Lies den Text trotzdem kurz durch.",
    report_send: "Bericht senden",
    report_keep: "Nicht senden",
};

const EN: Texts = Texts {
    thanks: "Thank you. You can close this tab.",
    in_browser: "Do this in the werkright browser window, then continue here.",
    done: "Done, continue",
    cancel: "Cancel",
    dry_run: "Dry run, nothing will be sent.",
    exactly_this: "Exactly this is sent once you approve.",
    approval_for: "Approval for",
    looks_right: "Looks right",
    approve: "Approve and send",
    decline: "Decline",
    site: "Site",
    instructions: "Version of the instructions",
    step: "Step",
    page: "Page",
    kind: "Kind of error",
    message: "Message",
    agent: "Agent version",
    system: "Operating system",
    report_for: "Report a problem with",
    report_note: "Exactly this goes to werkright once you agree. Your answers and files are not part of it. Still read the text before you send it.",
    report_send: "Send report",
    report_keep: "Do not send",
};
