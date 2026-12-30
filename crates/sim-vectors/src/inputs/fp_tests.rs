//! The FP classes' inputs are their committed files, byte for byte (tests/vectors/README.md, "Protected paths"), and the
//! results that the board recorded before there were any stay current.

use std::path::PathBuf;

use crate::cases::Class;
use crate::format::ResultFile;
use crate::plan::{Forbidden, Plan};
use crate::routes::{committed, is_fp_class};
use crate::tables::Set;

/// The file `name` of the committed vectors.
fn read(name: &str) -> String {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors");
    std::fs::read_to_string(root.join(name)).expect("the file reads")
}

/// The inputs of the class `slug` are its committed file.
fn check_committed(slug: &str) {
    let class = Class::find(slug).expect("the slug names a class");
    let written = super::inputs(class).to_text().expect("the file renders");
    let committed = read(&format!("inputs/{slug}.txt"));
    let mut lines = written.lines().zip(committed.lines());
    assert_eq!(lines.find(|(w, c)| w != c), None, "{slug}");
    assert_eq!(written.len(), committed.len(), "{slug}");
}

/// Every committed word of the class `slug` classifies: one of an `unpredictable-*` row in the plan of its encoding's
/// UNPREDICTABLE words, every other but a fixed one, whose fields may have values of no class, in its plan.
fn check_classified(slug: &str) {
    let class = Class::find(slug).expect("the slug names a class");
    let Class::Described(i) = class else {
        return;
    };
    let file = committed(slug);
    for (e, name) in class.encodings().into_iter().enumerate() {
        let plan = Plan::new((i, e));
        let forbidden = Forbidden::of(&plan);
        let fixed = crate::plan::hints::of(class.name(), name).fixed;
        let own = file.inputs.iter().filter(|x| x.encoding == name);
        for input in own.filter(|x| fixed.iter().all(|f| f.name != x.row)) {
            let word = input.insn.word();
            let classes = if input.row.starts_with("unpredictable-") {
                forbidden.field_classes(word)
            } else {
                plan.field_classes(word)
            };
            assert!(classes.iter().all(|c| !c.is_empty()), "{}", input.id());
        }
    }
}

/// Every class of the FPU has its test, and so has every committed inputs file with an FP class's header: the other
/// files are those of `items::tests::committed`, whose list fails for one whose header is neither.
#[test]
fn every_fp_class_has_its_test() {
    let mut classes: Vec<String> = Class::of(Set::Fpu).into_iter().map(Class::slug).collect();
    classes.sort();
    assert_eq!(SLUGS, classes);
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/inputs");
    let files = std::fs::read_dir(dir).expect("the directory reads");
    let mut files: Vec<String> = files
        .map(|entry| {
            let path = entry.expect("the entry reads").path();
            let slug = path.file_stem().and_then(|s| s.to_str());
            slug.expect("the name is utf-8").to_owned()
        })
        .filter(|slug| is_fp_class(slug))
        .collect();
    files.sort();
    assert_eq!(SLUGS, files);
}

/// The check `check` of the class `slug`.
fn check(slug: &str, check: fn(&str)) {
    check(slug);
}

sim_test_support::test_each!(check; const SLUGS: &[&str] = [
    undefined_fp = "undefined-fp",
    vabs = "vabs",
    vadd = "vadd",
    vcmp = "vcmp",
    vcmpe = "vcmpe",
    vcvt_between_floating_point_and_fixed_point = "vcvt-between-floating-point-and-fixed-point",
    vcvt_floating_point_to_integer = "vcvt-floating-point-to-integer",
    vcvt_integer_to_floating_point = "vcvt-integer-to-floating-point",
    vcvta = "vcvta",
    vcvtb = "vcvtb",
    vcvtm = "vcvtm",
    vcvtn = "vcvtn",
    vcvtp = "vcvtp",
    vcvtr = "vcvtr",
    vcvtt = "vcvtt",
    vdiv = "vdiv",
    vfma = "vfma",
    vfms = "vfms",
    vfnma = "vfnma",
    vfnms = "vfnms",
    vldm = "vldm",
    vldr = "vldr",
    vmaxnm = "vmaxnm",
    vminnm = "vminnm",
    vmla = "vmla",
    vmls = "vmls",
    vmov_between_general_purpose_register_and_single_precision_register = "vmov-between-general-purpose-register-and-single-precision-register",
    vmov_between_two_general_purpose_registers_and_two_single_precision_registers = "vmov-between-two-general-purpose-registers-and-two-single-precision-registers",
    vmov_immediate = "vmov-immediate",
    vmov_register = "vmov-register",
    vmrs = "vmrs",
    vmsr = "vmsr",
    vmul = "vmul",
    vneg = "vneg",
    vnmla = "vnmla",
    vnmls = "vnmls",
    vnmul = "vnmul",
    vrinta = "vrinta",
    vrintm = "vrintm",
    vrintn = "vrintn",
    vrintp = "vrintp",
    vrintr = "vrintr",
    vrintx = "vrintx",
    vrintz = "vrintz",
    vsel = "vsel",
    vsqrt = "vsqrt",
    vstm = "vstm",
    vstr = "vstr",
    vsub = "vsub",
]; [
    its_inputs_are_committed = super::check_committed,
    its_words_classify = super::check_classified,
]);

/// Each result of an integer class has its input's hash, which no FP default is part of, so `record` steps none again.
#[test]
fn the_integer_results_stay_current() {
    for slug in ["add-immediate", "nocp"] {
        let text = read(&format!("results/{slug}.txt"));
        let results = ResultFile::parse(&text, &committed(slug)).expect("the results parse");
        assert_eq!(results.results.len() + 1, text.lines().count(), "{slug}");
    }
}
