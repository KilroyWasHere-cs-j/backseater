//! Short-term memory for voice questions, so follow-ups like "next", "what was step three" or
//! "and for the other mode?" make sense, and long procedures can be read out in chunks.

use std::time::{Duration, Instant};

pub struct Turn {
    pub question: String,
    pub answer: String,
}

#[derive(Default)]
pub struct Conversation {
    /// Which module's manual this conversation is about.
    module: Option<String>,
    turns: Vec<Turn>,
    last_at: Option<Instant>,
    /// What the manual is searched for: the current topic, kept across short follow-ups.
    topic: String,
}

/// Words that mean "forget what we were talking about".
pub fn is_reset(question: &str) -> bool {
    let q: String = question.to_lowercase().chars().filter(|c| c.is_alphanumeric() || *c == ' ').collect();
    let q = q.trim();
    ["new topic", "start over", "forget that", "forget it", "new question", "never mind", "clear history", "start again"]
        .iter()
        .any(|p| q == *p || q.starts_with(&format!("{p} ")))
        || ["clear", "reset"].contains(&q)
}

/// Does the question ask for a whole procedure? Those need more of the manual in view.
pub fn wants_procedure(question: &str) -> bool {
    let q = question.to_lowercase();
    ["procedure", "walk me through", "step by step", "steps", "checklist", "cold start", "startup", "start up", "how do i start", "how to start", "shutdown", "shut down"]
        .iter()
        .any(|p| q.contains(p))
}

impl Conversation {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.turns.len()
    }

    /// Forget everything if the module changed or it has been quiet too long.
    pub fn prepare(&mut self, module: Option<&str>, max_age: Duration) {
        let stale = self.last_at.is_some_and(|t| t.elapsed() > max_age);
        if stale || self.module.as_deref() != module {
            self.clear();
            self.module = module.map(str::to_owned);
        }
    }

    /// The text to search the manual for. A short follow-up ("next", "and the other one?")
    /// keeps the topic of the conversation; a fuller question starts a new topic.
    pub fn search_query(&mut self, question: &str, short_words: usize) -> String {
        let is_follow_up = !self.turns.is_empty() && question.split_whitespace().count() <= short_words;
        if is_follow_up {
            format!("{} {}", self.topic, question)
        } else {
            self.topic = question.to_owned();
            question.to_owned()
        }
    }

    pub fn is_follow_up(&self) -> bool {
        !self.turns.is_empty()
    }

    pub fn record(&mut self, question: &str, answer: &str, keep: usize) {
        self.turns.push(Turn { question: question.to_owned(), answer: answer.to_owned() });
        let extra = self.turns.len().saturating_sub(keep.max(1));
        self.turns.drain(..extra);
        self.last_at = Some(Instant::now());
    }

    /// The earlier turns as text for the prompt, or nothing at the start of a conversation.
    pub fn as_prompt(&self) -> String {
        if self.turns.is_empty() {
            return String::new();
        }
        let mut s = String::from("Conversation so far (oldest first):\n");
        for t in &self.turns {
            s.push_str(&format!("Pilot: {}\nYou: {}\n", t.question, clip(&t.answer, 900)));
        }
        s.push('\n');
        s
    }
}

fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let cut: String = text.chars().take(max).collect();
    format!("{cut}…")
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(3600);

    #[test]
    fn short_follow_ups_keep_the_topic_and_new_questions_replace_it() {
        let mut c = Conversation::new();
        c.prepare(Some("f16"), LONG);
        assert_eq!(c.search_query("How do I align the INS?", 6), "How do I align the INS?");
        c.record("How do I align the INS?", "Step one...", 6);
        assert_eq!(c.search_query("next", 6), "How do I align the INS? next");
        c.record("next", "Step six...", 6);
        assert_eq!(c.search_query("next", 6), "How do I align the INS? next");
        let new = "What are the HARM modes and how do I select them?";
        assert_eq!(c.search_query(new, 6), new);
        assert_eq!(c.search_query("and then?", 6), format!("{new} and then?"));
    }

    #[test]
    fn history_is_trimmed_to_the_newest_turns() {
        let mut c = Conversation::new();
        for i in 0..5 {
            c.record(&format!("q{i}"), &format!("a{i}"), 3);
        }
        let p = c.as_prompt();
        assert!(!p.contains("q1") && p.contains("q2") && p.contains("q4"));
        assert_eq!(c.len(), 3);
    }

    #[test]
    fn a_new_module_or_a_long_silence_forgets() {
        let mut c = Conversation::new();
        c.prepare(Some("f16"), LONG);
        c.record("q", "a", 6);
        c.prepare(Some("f16"), LONG);
        assert_eq!(c.len(), 1);
        c.prepare(Some("c130j"), LONG);
        assert_eq!(c.len(), 0);
        c.record("q", "a", 6);
        std::thread::sleep(Duration::from_millis(5));
        c.prepare(Some("c130j"), Duration::from_millis(1));
        assert_eq!(c.len(), 0);
    }

    #[test]
    fn spoken_resets_are_recognised() {
        assert!(is_reset("Start over."));
        assert!(is_reset("new topic, how do I start the engines"));
        assert!(!is_reset("how do I reset the INS"));
    }

    #[test]
    fn procedure_questions_are_spotted() {
        assert!(wants_procedure("Walk me through the cold start"));
        assert!(wants_procedure("what are the steps to align the INS"));
        assert!(!wants_procedure("what is the bingo setting"));
    }

    #[test]
    fn nothing_to_say_at_the_start() {
        assert_eq!(Conversation::new().as_prompt(), "");
    }
}
