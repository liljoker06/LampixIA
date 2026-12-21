//! What the user chose in the message box for the next answer: the tools, the mode (what the
//! model may do to the project's files, see [`Mode`]) and how hard it thinks first.

use djinio_core::Mode;
use djinio_inference::{Effort as Level, Thinking};
use serde::Deserialize;

/// What the user turned on for a message.
#[derive(Debug, Clone, Copy, Default)]
pub struct Asked {
    pub web: bool,
    pub files: bool,
    pub agents: bool,
    pub mode: Mode,
}

/// How hard a reasoning model thinks before it answers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Effort {
    /// The answer starts at once.
    #[default]
    Off,
    Low,
    Medium,
    High,
}

impl Effort {
    /// `room`: the tokens left in the model's context, when it is known. The thinking takes
    /// half of it at most: the answer must fit as well.
    pub fn thinking(self, room: Option<u32>) -> Thinking {
        let (effort, budget) = match self {
            Self::Off => return Thinking::Off,
            Self::Low => (Level::Low, 1_024),
            Self::Medium => (Level::Medium, 4_096),
            Self::High => (Level::High, 16_384),
        };
        Thinking::On { effort, budget: room.map_or(budget, |room| budget.min(room / 2)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn more_effort_thinks_longer_but_leaves_room_to_answer() {
        let budget = |effort: Effort, room| match effort.thinking(room) {
            Thinking::On { budget, .. } => budget,
            other => panic!("{other:?}"),
        };
        assert_eq!(Effort::Off.thinking(Some(8_000)), Thinking::Off);
        assert_eq!(budget(Effort::Low, None), 1_024);
        assert!(budget(Effort::Low, None) < budget(Effort::Medium, None));
        assert!(budget(Effort::Medium, None) < budget(Effort::High, None));
        assert_eq!(budget(Effort::High, Some(100_000)), 16_384);
        assert_eq!(budget(Effort::High, Some(3_000)), 1_500);
        assert_eq!(budget(Effort::Low, Some(0)), 0);
    }

    #[test]
    fn the_choices_arrive_as_the_ui_writes_them() {
        assert_eq!(serde_json::from_str::<Effort>(r#""off""#).unwrap(), Effort::Off);
        assert_eq!(serde_json::from_str::<Effort>(r#""high""#).unwrap(), Effort::High);
        assert_eq!(serde_json::from_str::<Mode>(r#""plan""#).unwrap(), Mode::Plan);
        assert!(serde_json::from_str::<Mode>(r#""yolo""#).is_err());
    }
}
