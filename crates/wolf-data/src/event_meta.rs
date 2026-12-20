//! Start conditions of common events and map event pages.

/// When a common event starts by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CeTrigger {
    /// Only when called.
    Call,
    /// Once, when its condition holds; blocks the hero while it runs.
    Auto,
    /// Every frame while its condition holds, alongside everything else.
    Parallel,
    /// Like `Parallel`, also during other events.
    ParallelAlways,
}

/// When a map event page starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageTrigger {
    Confirm,
    Auto,
    Parallel,
    HeroTouch,
    EventTouch,
    Other(u8),
}

/// One comparison `var <op> value`. `var` and `value` are raw value references; `op` is Wolf's
/// operator number (0 `>`, 1 `>=`, 2 `==`, 3 `<=`, 4 `<`, 5 `!=`, 6 bit-and).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Condition {
    pub op: u8,
    pub var: u32,
    pub value: u32,
}

/// The 11 header bytes of a common event: trigger, condition, argument counts.
pub(crate) fn decode_header(b: &[u8; 11]) -> (CeTrigger, Condition, u8, u8) {
    let trigger = match b[0] & 0x0F {
        1 => CeTrigger::Auto,
        2 => CeTrigger::Parallel,
        3 => CeTrigger::ParallelAlways,
        _ => CeTrigger::Call,
    };
    let var = u32::from_le_bytes([b[1], b[2], b[3], b[4]]);
    let value = u32::from_le_bytes([b[5], b[6], b[7], b[8]]);
    (
        trigger,
        Condition {
            op: b[0] >> 4,
            var,
            value,
        },
        b[9],
        b[10],
    )
}

/// A page's 33-byte condition block: trigger plus the enabled conditions, in order.
pub(crate) fn decode_page_conditions(b: &[u8]) -> (PageTrigger, Vec<Condition>) {
    let trigger = match b.first().copied().unwrap_or(0) {
        0 => PageTrigger::Confirm,
        1 => PageTrigger::Auto,
        2 => PageTrigger::Parallel,
        3 => PageTrigger::HeroTouch,
        4 => PageTrigger::EventTouch,
        other => PageTrigger::Other(other),
    };
    if b.len() < 33 {
        return (trigger, Vec::new());
    }
    let word = |at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    let conditions = (0..4)
        .filter(|&i| b[1 + i] & 1 != 0)
        .map(|i| Condition {
            op: b[1 + i] >> 4,
            var: word(5 + 4 * i),
            value: word(21 + 4 * i),
        })
        .collect();
    (trigger, conditions)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_decodes_trigger_condition_and_args() {
        let b = [0x21, 5, 0, 0, 0, 1, 0, 0, 0, 2, 1];
        assert_eq!(
            decode_header(&b),
            (
                CeTrigger::Auto,
                Condition {
                    op: 2,
                    var: 5,
                    value: 1
                },
                2,
                1
            )
        );
    }

    #[test]
    fn header_maps_every_trigger() {
        let t = |c: u8| decode_header(&[c, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]).0;
        assert_eq!(t(0), CeTrigger::Call);
        assert_eq!(t(2), CeTrigger::Parallel);
        assert_eq!(t(3), CeTrigger::ParallelAlways);
        assert_eq!(t(9), CeTrigger::Call);
    }

    fn block(trigger: u8, cond: [u8; 4]) -> Vec<u8> {
        let mut b = vec![trigger];
        b.extend(cond);
        for v in [7u32, 8, 9, 10] {
            b.extend(v.to_le_bytes());
        }
        for v in [1u32, 2, 3, 4] {
            b.extend(v.to_le_bytes());
        }
        b
    }

    #[test]
    fn page_keeps_only_enabled_conditions() {
        let (t, c) = decode_page_conditions(&block(1, [0x21, 0x20, 0x41, 0x20]));
        assert_eq!(t, PageTrigger::Auto);
        assert_eq!(
            c,
            vec![
                Condition {
                    op: 2,
                    var: 7,
                    value: 1
                },
                Condition {
                    op: 4,
                    var: 9,
                    value: 3
                }
            ]
        );
    }

    #[test]
    fn page_trigger_values() {
        let t = |v| decode_page_conditions(&block(v, [0; 4])).0;
        assert_eq!(t(0), PageTrigger::Confirm);
        assert_eq!(t(2), PageTrigger::Parallel);
        assert_eq!(t(3), PageTrigger::HeroTouch);
        assert_eq!(t(4), PageTrigger::EventTouch);
        assert_eq!(t(7), PageTrigger::Other(7));
    }

    #[test]
    fn short_page_block_has_no_conditions() {
        assert_eq!(decode_page_conditions(&[1, 2]), (PageTrigger::Auto, vec![]));
    }
}
