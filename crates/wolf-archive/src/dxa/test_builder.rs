//! Test-only writer for small, uncompressed DXA v8 archives.

use crate::key::{key_conv, key_create};

const MAX: u64 = u64::MAX;

type DirFiles<'a> = Vec<(Vec<u8>, Vec<(Vec<u8>, &'a [u8])>)>;
/// (name, containing dir, bytes, data offset)
type PlainFile<'a> = (Vec<u8>, Option<Vec<u8>>, &'a [u8], u64);

fn name_entry(name: &[u8]) -> Vec<u8> {
    let pack = if name.is_empty() { 0 } else { (name.len() + 1).div_ceil(4) };
    let upper: Vec<u8> = name.iter().map(|b| b.to_ascii_uppercase()).collect();
    let parity = upper.iter().fold(0u16, |a, &b| a.wrapping_add(u16::from(b)));
    let mut v = Vec::new();
    v.extend_from_slice(&(pack as u16).to_le_bytes());
    v.extend_from_slice(&parity.to_le_bytes());
    let mut u = upper.clone();
    u.resize(pack * 4, 0);
    let mut o = name.to_vec();
    o.resize(pack * 4, 0);
    v.extend_from_slice(&u);
    v.extend_from_slice(&o);
    if pack == 0 {
        v.extend_from_slice(&[0, 0, 0, 0]);
    }
    v
}

fn file_head(name_addr: u64, attr: u64, data_addr: u64, size: u64) -> Vec<u8> {
    let mut v = Vec::new();
    for x in [name_addr, attr, 0, 0, 0, data_addr, size, MAX, MAX] {
        v.extend_from_slice(&x.to_le_bytes());
    }
    v
}

fn dir(dir_addr: u64, parent: u64, num: u64, first: u64) -> Vec<u8> {
    let mut v = Vec::new();
    for x in [dir_addr, parent, num, first] {
        v.extend_from_slice(&x.to_le_bytes());
    }
    v
}

/// Builds an archive. Paths are raw bytes split on `/` with at most one
/// directory level. `flags` must include `NO_HEAD_PRESS` (0x2).
pub(crate) fn build_archive_raw(files: &[(&[u8], &[u8])], flags: u32, key: Option<&[u8]>) -> Vec<u8> {
    assert!(flags & 0x2 != 0);
    let split = |p: &[u8]| -> (Option<Vec<u8>>, Vec<u8>) {
        match p.iter().position(|&b| b == b'/') {
            Some(i) => (Some(p[..i].to_vec()), p[i + 1..].to_vec()),
            None => (None, p.to_vec()),
        }
    };
    let mut root_files = Vec::new();
    let mut dirs: DirFiles = Vec::new();
    for (p, d) in files {
        match split(p) {
            (None, n) => root_files.push((n, *d)),
            (Some(dn), n) => match dirs.iter_mut().find(|(x, _)| *x == dn) {
                Some((_, v)) => v.push((n, *d)),
                None => dirs.push((dn, vec![(n, *d)])),
            },
        }
    }

    let mut names = name_entry(b"");
    let add_name = |n: &[u8], names: &mut Vec<u8>| {
        let a = names.len() as u64;
        names.extend(name_entry(n));
        a
    };
    let mut data = Vec::new();
    let mut plain_files: Vec<PlainFile> = Vec::new();
    let mut fp = file_head(0, 0x10, 0, 0); // root
    let mut dp = Vec::new();
    let root_count = (root_files.len() + dirs.len()) as u64;
    dp.extend(dir(0, MAX, root_count, 72));
    let mut sub_heads = Vec::new();
    let mut next_fh = 72 + 72 * root_count;
    for (n, d) in &root_files {
        let na = add_name(n, &mut names);
        plain_files.push((n.clone(), None, d, data.len() as u64));
        fp.extend(file_head(na, 0x20, data.len() as u64, d.len() as u64));
        data.extend_from_slice(d);
    }
    for (i, (dn, children)) in dirs.iter().enumerate() {
        let na = add_name(dn, &mut names);
        let dir_fh_addr = fp.len() as u64;
        let dir_off = 32 * (i as u64 + 1);
        fp.extend(file_head(na, 0x10, dir_off, 0));
        let mut heads = Vec::new();
        for (n, d) in children {
            let na = add_name(n, &mut names);
            plain_files.push((n.clone(), Some(dn.clone()), d, data.len() as u64));
            heads.extend(file_head(na, 0x20, data.len() as u64, d.len() as u64));
            data.extend_from_slice(d);
        }
        dp.extend(dir(dir_fh_addr, 0, children.len() as u64, next_fh));
        next_fh += heads.len() as u64;
        sub_heads.extend(heads);
    }
    fp.extend(sub_heads);

    let data_start = 64u64;
    let name_start = data_start + data.len() as u64;
    let mut tables = names.clone();
    let file_table = tables.len() as u64;
    tables.extend(&fp);
    let dir_table = tables.len() as u64;
    tables.extend(&dp);

    if let Some(k) = key {
        let gk = key_create(k);
        key_conv(&mut tables, 0, &gk);
        for (n, d, bytes, off) in &plain_files {
            let mut s = k.to_vec();
            s.extend(n.iter().map(|b| b.to_ascii_uppercase()));
            if let Some(d) = d {
                s.extend(d.iter().map(|b| b.to_ascii_uppercase()));
            }
            let fk = key_create(&s);
            let o = *off as usize;
            key_conv(&mut data[o..o + bytes.len()], bytes.len() as u64, &fk);
        }
    }

    let mut out = Vec::new();
    out.extend_from_slice(b"DX");
    out.extend_from_slice(&8u16.to_le_bytes());
    out.extend_from_slice(&(tables.len() as u32).to_le_bytes());
    for x in [data_start, name_start, file_table, dir_table] {
        out.extend_from_slice(&x.to_le_bytes());
    }
    out.extend_from_slice(&932u32.to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    out.push(0xFF);
    out.extend_from_slice(&[0u8; 15]);
    out.extend(data);
    out.extend(tables);
    out
}

pub(crate) fn build_archive(files: &[(&str, &[u8])], flags: u32, key: Option<&[u8]>) -> Vec<u8> {
    let raw: Vec<(&[u8], &[u8])> = files.iter().map(|(p, d)| (p.as_bytes(), *d)).collect();
    build_archive_raw(&raw, flags, key)
}
