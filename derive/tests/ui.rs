//! Exact messages for errors produced by the macro itself. Errors that come
//! from rustc are left out because their wording depends on the toolchain.
//! Run with TRYBUILD=overwrite to update the expected output.
#[test]
fn diagnostics() {
    trybuild::TestCases::new().compile_fail("tests/ui/*.rs");
}
