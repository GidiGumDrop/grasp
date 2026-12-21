//! Helper functions for `facts::stage_streamed` and constant-position pre-filtering.

use crate::facts::{Patterns, Stream};
use grasp_ir::Want;
use grasp_link::{EmitFilter, Linker};
use rustc_hash::FxHashSet;

pub(crate) fn emit_filter(tests: &Patterns) -> EmitFilter {
    let Some(Some(pats)) = tests.get("arg") else {
        return EmitFilter::NONE;
    };
    let mut keys = FxHashSet::default();
    let mut all_keys = true;
    let mut str_only = !pats.is_empty();
    for p in pats {
        match p.iter().find(|(i, _)| *i == 1) {
            Some((_, k)) => {
                keys.insert(k.clone());
            }
            None => all_keys = false,
        }
        if !p.iter().any(|(i, v)| *i == 2 && v.starts_with("str(")) {
            str_only = false;
        }
    }
    EmitFilter {
        arg_keys: all_keys.then_some(keys),
        arg_str_only: str_only,
    }
}

pub(crate) fn stage_lang(
    lang: &'static str,
    lang_files: Vec<(String, Vec<u8>)>,
    manifests: &crate::program::Manifests,
    want: Want,
    do_link: bool,
    st: &mut Stream<'_>,
    broken: &mut Vec<String>,
) -> Result<(f64, f64), String> {
    let mut lk = Linker::one_shot(lang);
    const CHUNK: usize = 256;
    let (mut parse_t, mut link_t) = (0.0f64, 0.0f64);
    let empty_wanted: FxHashSet<&'static str> = FxHashSet::default();
    let emit_want = Want(want.0 & !Want::LINK);
    if do_link {
        let index_want = if lang == "rust" {
            Want(Want::LINK | Want::DEFS)
        } else {
            Want(Want::LINK)
        };
        for chunk in lang_files.chunks(CHUNK) {
            let t = std::time::Instant::now();
            let mut irs = manifests.parse_batch(lang, chunk, index_want);
            parse_t += t.elapsed().as_secs_f64();
            let t = std::time::Instant::now();
            for ir in &irs {
                if let Some(e) = &ir.error {
                    broken.push(format!("{}: {e}", ir.path));
                }
            }
            lk.add_one_shot(&mut irs, &empty_wanted);
            link_t += t.elapsed().as_secs_f64();
        }
    }
    for chunk in lang_files.chunks(CHUNK) {
        let t = std::time::Instant::now();
        let irs = manifests.parse_batch(lang, chunk, emit_want);
        parse_t += t.elapsed().as_secs_f64();
        let t = std::time::Instant::now();
        for ir in &irs {
            if !do_link && let Some(e) = &ir.error {
                broken.push(format!("{}: {e}", ir.path));
            }
            st.emit(&mut lk, ir)?;
        }
        link_t += t.elapsed().as_secs_f64();
    }
    Ok((parse_t, link_t))
}
