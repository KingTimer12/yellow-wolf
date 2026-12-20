use fenriir::rpg::coder::{Decoded, FileType};
use fenriir::rpg::common_events::CommonEvents;

use crate::text::decode;
use crate::{Command, DataError};

/// One common event from `BasicData/CommonEvent.dat`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommonEvent {
    pub id: u32,
    pub name: String,
    pub commands: Vec<Command>,
}

impl CommonEvent {
    /// All common events of a `CommonEvent.dat`, in file order.
    pub fn list_from_bytes(bytes: &[u8]) -> Result<Vec<Self>, DataError> {
        let decoded = Decoded::load(bytes, FileType::CommonEvent, None)?;
        let mut cursor = decoded.cursor();
        let events = CommonEvents::parse(&mut cursor)?;
        let utf8 = cursor.is_utf8();
        Ok(events
            .events
            .iter()
            .map(|e| Self {
                id: e.id,
                name: decode(&e.name, utf8),
                commands: e.commands.iter().map(|c| Command::from_fenriir(c, utf8)).collect(),
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::CommonEvent;

    #[test]
    fn common_events_reject_garbage() {
        assert!(CommonEvent::list_from_bytes(&[1, 2, 3]).is_err());
    }
}
