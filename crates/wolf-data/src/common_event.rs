use fenriir::rpg::coder::{Decoded, FileType};
use fenriir::rpg::common_events::{CommonEvents, EventTail};

use crate::text::decode;
use crate::event_meta::decode_header;
use crate::{CeTrigger, Command, Condition, DataError};

/// One common event from `BasicData/CommonEvent.dat`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommonEvent {
    pub id: u32,
    pub name: String,
    pub commands: Vec<Command>,
    pub trigger: CeTrigger,
    /// Start condition for `Auto` / `Parallel` triggers.
    pub condition: Condition,
    /// Declared numeric and string arguments.
    pub num_args: u8,
    pub str_args: u8,
    /// Self-variable slot returned to the caller, when the event returns a value.
    pub return_var: Option<u32>,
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
            .map(|e| {
                // The 11 header bytes fenriir keeps as two unknown fields.
                let mut header = [0u8; 11];
                header[..4].copy_from_slice(&e.unknown1.to_le_bytes());
                for (dst, src) in header[4..].iter_mut().zip(e.unknown2.as_slice()) {
                    *dst = *src;
                }
                let (trigger, condition, num_args, str_args) = decode_header(&header);
                let return_var = match &e.tail {
                    EventTail::Modern { extra: Some(extra), .. } => Some(extra.unknown12),
                    _ => None,
                };
                Self {
                    id: e.id,
                    name: decode(&e.name, utf8),
                    commands: e.commands.iter().map(|c| Command::from_fenriir(c, utf8)).collect(),
                    trigger,
                    condition,
                    num_args,
                    str_args,
                    return_var,
                }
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
