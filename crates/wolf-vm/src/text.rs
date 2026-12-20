//! Expansion of the value escapes in event text (`\v[n]`, `\cself[n]`, `\udb[t:d:f]`, ...).
//! Formatting escapes (`\f[n]`, `\c[n]`, `\E`, ...) are kept for the renderer.

use crate::value::DbKind;
use crate::vars::{Ctx, Vars};

/// Replace every value escape in `text`. Escape arguments may hold escapes themselves; they
/// are expanded first.
pub fn expand(text: &str, vars: &mut Vars, ctx: &Ctx) -> String {
    let chars: Vec<char> = text.chars().collect();
    expand_chars(&chars, vars, ctx)
}

fn expand_chars(chars: &[char], vars: &mut Vars, ctx: &Ctx) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '\\' {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let name_end = (i + 1..chars.len()).find(|&j| !chars[j].is_ascii_alphabetic()).unwrap_or(chars.len());
        let Some(close) = (name_end > i + 1 && chars.get(name_end) == Some(&'['))
            .then(|| matching_bracket(chars, name_end))
            .flatten()
        else {
            out.push('\\');
            i += 1;
            continue;
        };
        let name: String = chars[i + 1..name_end].iter().collect();
        let inner = expand_chars(&chars[name_end + 1..close], vars, ctx);
        match substitute(&name, &inner, vars, ctx) {
            Some(value) => out.push_str(&value),
            None => {
                out.push('\\');
                out.push_str(&name);
                out.push('[');
                out.push_str(&inner);
                out.push(']');
            }
        }
        i = close + 1;
    }
    out
}

/// Index of the `]` closing the `[` at `open`.
fn matching_bracket(chars: &[char], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (k, c) in chars.iter().enumerate().skip(open) {
        match c {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
    }
    None
}

/// The value of escape `name[arg]`, or `None` when it is not a value escape.
fn substitute(name: &str, arg: &str, vars: &mut Vars, ctx: &Ctx) -> Option<String> {
    let base = match name {
        "v" => 2_000_000,
        "s" => 3_000_000,
        "self" => 1_100_000,
        "cself" => 1_600_000,
        "sys" => 9_000_000,
        "sysS" => 9_900_000,
        "udb" => return db_cell(DbKind::User, arg, vars),
        "cdb" => return db_cell(DbKind::Changeable, arg, vars),
        "sdb" => return db_cell(DbKind::System, arg, vars),
        _ => return None,
    };
    let n: u32 = arg.trim().parse().ok()?;
    Some(vars.text(ctx, base + n))
}

fn db_cell(kind: DbKind, arg: &str, vars: &Vars) -> Option<String> {
    let mut parts = arg.split(':').map(|p| p.trim().parse::<u32>());
    let (Some(Ok(ty)), Some(Ok(row)), Some(Ok(field)), None) = (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    Some(match vars.dbs.get(kind, ty, row, field) {
        Some(wolf_data::DbValue::Str(s)) => s.clone(),
        Some(wolf_data::DbValue::Int(v)) => v.to_string(),
        None => String::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::expand;
    use crate::vars::Ctx;
    use crate::vars::tests::vars;

    const CE: Ctx = Ctx { ce: Some(3), map: 1, event: Some(2) };

    #[test]
    fn nested_common_event_self_escapes() {
        let mut v = vars();
        v.set_num(&CE, 1_600_019, 24);
        v.set_text(&CE, 1_600_005, "Hi".into());
        assert_eq!(expand("\\E\\f[\\cself[19]]\\cself[5]", &mut v, &CE), "\\E\\f[24]Hi");
    }

    #[test]
    fn variables_strings_and_self() {
        let mut v = vars();
        v.set_num(&CE, 2_000_003, 7);
        v.set_text(&CE, 3_000_001, "s1".into());
        v.set_num(&CE, 1_100_004, 4);
        v.set_num(&CE, 9_000_002, 2);
        assert_eq!(expand("a\\v[3]b\\s[1]c\\self[4]\\sys[2]", &mut v, &CE), "a7bs1c42");
    }

    #[test]
    fn database_escapes() {
        let mut v = vars();
        assert_eq!(expand("\\udb[0:1:1]/\\cdb[0:0:0]/\\sdb[0:1:0]", &mut v, &CE), "b/7/8");
    }

    #[test]
    fn unknown_and_broken_escapes_stay() {
        let mut v = vars();
        assert_eq!(expand("\\zz[1] \\c[2] 50% \\v[", &mut v, &CE), "\\zz[1] \\c[2] 50% \\v[");
        assert_eq!(expand("end\\", &mut v, &CE), "end\\");
    }
}
