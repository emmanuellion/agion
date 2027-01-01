//! Spots a model that goes round in circles, in its thinking, its answer or the
//! arguments of a call. Left alone, it writes the same passages until the token
//! limit: minutes, and the whole budget of the answer.

use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};

/// `finish_reason` of an answer Agion cut because it was looping.
pub const LOOPED: &str = "looped";

/// Words in a passage, and passages between two looks.
const PASSAGE: usize = 8;
const SLICE: usize = 2000;
/// Characters of a word: a run of zeros has no spaces.
const WORD: usize = 16;
/// Slices in a row made mostly of passages already written. Measured on 450 long
/// thoughts of a benchmark: real ones go back over a slice or two, not three.
const SLICES: u32 = 3;
/// Share of a slice already written, in percent. A file may well repeat itself:
/// there, only a slice with almost nothing else counts.
const THOUGHT: usize = 50;
const WRITTEN: usize = 95;
/// Bytes after which thinking is cut whatever it says: some loops change a word
/// each time round. The longest one seen to end by itself was under 310 000.
const LONGEST: usize = 350_000;

/// Characters kept of a text that went round in circles: its start, before the loop.
const KEPT: usize = 6000;

pub(super) fn keep_start(text: &mut String) {
    if let Some((end, _)) = text.char_indices().nth(KEPT) {
        text.truncate(end);
        text.push_str("\n\n[…]");
    }
}

/// What the model is writing.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) enum Part {
    #[default]
    Thinking,
    Answer,
    /// The arguments of this call.
    Call(usize),
}

/// Reads what the model writes as it comes.
#[derive(Default)]
pub(super) struct LoopWatch {
    part: Part,
    /// Bytes already read.
    read: usize,
    word: DefaultHasher,
    /// Characters of the current word.
    length: usize,
    /// The last words, by digest.
    last: [u64; PASSAGE],
    words: usize,
    seen: HashSet<u64>,
    /// In the current slice: passages read, and those written before.
    passages: usize,
    known: usize,
    slices: u32,
}

impl LoopWatch {
    /// Reads what was added to the part being written. True once it goes round
    /// in circles.
    pub(super) fn is_looping(&mut self, part: Part, text: &str) -> bool {
        if part != self.part {
            *self = Self {
                part,
                ..Default::default()
            };
        }
        for c in text.get(self.read..).unwrap_or_default().chars() {
            // Chinese or Japanese has no spaces: each character is a word.
            let alone = c >= '\u{2E80}';
            if c.is_whitespace() || alone {
                self.end_word();
            }
            if !c.is_whitespace() {
                c.hash(&mut self.word);
                self.length += 1;
            }
            if alone || self.length == WORD {
                self.end_word();
            }
        }
        self.read = text.len();
        self.slices >= SLICES || part == Part::Thinking && self.read >= LONGEST
    }

    fn end_word(&mut self) {
        if std::mem::take(&mut self.length) == 0 {
            return;
        }
        self.last.rotate_left(1);
        self.last[PASSAGE - 1] = std::mem::take(&mut self.word).finish();
        self.words += 1;
        if self.words < PASSAGE {
            return;
        }
        let mut passage = DefaultHasher::new();
        self.last.hash(&mut passage);
        self.passages += 1;
        if !self.seen.insert(passage.finish()) {
            self.known += 1;
        }
        if self.passages == SLICE {
            let share = match self.part {
                Part::Thinking => THOUGHT,
                _ => WRITTEN,
            };
            if self.known * 100 >= SLICE * share {
                self.slices += 1;
            } else {
                self.slices = 0;
            }
            (self.passages, self.known) = (0, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fed by small pieces, as a stream comes. Bytes read when it was cut.
    fn cut_at(text: &str) -> Option<usize> {
        cut_in(Part::Thinking, text)
    }

    fn cut_in(part: Part, text: &str) -> Option<usize> {
        let mut watch = LoopWatch::default();
        let mut end = 0;
        while end < text.len() {
            end = (end + 37).min(text.len());
            while !text.is_char_boundary(end) {
                end += 1;
            }
            if watch.is_looping(part, &text[..end]) {
                return Some(end);
            }
        }
        None
    }

    fn fresh(words: std::ops::Range<usize>) -> String {
        words.map(|n| format!("mot{n} ")).collect()
    }

    #[test]
    fn a_thought_that_repeats_itself_is_cut_early() {
        let text = fresh(0..3000)
            + &"Attends, essayons encore la même idée, sans rien changer. ".repeat(20_000);
        let at = cut_at(&text).expect("a loop");
        assert!(at < 100_000, "{at}");
    }

    #[test]
    fn a_loop_without_spaces_is_seen() {
        assert!(cut_at(&"让我再想一想这个问题到底怎么解决".repeat(2000)).is_some());
        assert!(cut_at(&"0".repeat(200_000)).is_some_and(|at| at < 120_000));
    }

    #[test]
    fn a_file_may_repeat_itself_but_not_be_a_loop() {
        // Half of each line is the same as before.
        let table: String = (0..3000)
            .map(|n| format!("<tr class=\"row\"><td> a b c d e f g h i j </td><td>{n}</td></tr>\n"))
            .collect();
        assert_eq!(cut_in(Part::Call(0), &table), None);
        let same = "<p>Hello <div a=\"x\" / ></p>, ".repeat(9000);
        assert!(cut_in(Part::Call(0), &same).is_some());
        assert!(cut_in(Part::Answer, &same).is_some());
    }

    #[test]
    fn each_part_is_read_from_its_start() {
        let mut watch = LoopWatch::default();
        assert!(!watch.is_looping(Part::Thinking, &fresh(0..100)));
        // Shorter than what was read of the thinking.
        assert!(!watch.is_looping(Part::Call(0), "é"));
        assert!(watch.is_looping(Part::Call(1), &"0 ".repeat(9000)));
    }

    #[test]
    fn a_long_thought_that_moves_on_is_left_alone() {
        // It goes back over one long passage, then goes on.
        let again = fresh(0..4000);
        let text = fresh(0..12_000) + &again + &fresh(12_000..24_000);
        assert!(text.len() < LONGEST);
        assert_eq!(cut_at(&text), None);
    }

    #[test]
    fn a_thought_without_end_is_cut() {
        assert!(cut_at(&fresh(0..60_000)).is_some_and(|at| at < LONGEST + 100));
    }
}
