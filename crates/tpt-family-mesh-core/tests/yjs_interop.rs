// SPDX-License-Identifier: MIT OR Apache-2.0
//! Cross-engine check between JS Yjs (apps/hub) and yrs (this crate).
//!
//! - Reads `fixtures/yjs/js-state.bin`, a full v1 state written by Yjs 13,
//!   and checks its content.
//! - Writes `fixtures/yjs/yrs-state.bin`, a full v1 state from yrs, for the
//!   vitest file `apps/hub/tests/unit/yjsInterop.test.ts` to read.
//!
//! The yrs document uses a fixed client id, so its bytes are deterministic.
//! The fixture is rewritten only when its content differs.

use std::path::PathBuf;

use tpt_family_mesh_core::sync::apply_update;
use yrs::types::Value;
use yrs::{Any, Array, Doc, Map, ReadTxn, StateVector, Transact, Update};
use yrs::updates::decoder::Decode;

const YRS_CLIENT_ID: u64 = 0x1F2E_3D4C;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("yjs")
        .join(name)
}

fn messages(doc: &Doc) -> Vec<String> {
    let arr = doc.get_or_insert_array("messages");
    let txn = doc.transact();
    arr.iter(&txn)
        .map(|v| match v {
            Value::Any(Any::String(s)) => s.to_string(),
            other => panic!("expected a string, got {other:?}"),
        })
        .collect()
}

fn grocery(doc: &Doc) -> Option<String> {
    let map = doc.get_or_insert_map("lists");
    let txn = doc.transact();
    match map.get(&txn, "groceries") {
        Some(Value::Any(Any::String(s))) => Some(s.to_string()),
        _ => None,
    }
}

#[test]
fn reads_state_written_by_yjs() {
    let bytes = std::fs::read(fixture("js-state.bin")).expect("js-state.bin fixture");
    let doc = Doc::new();
    apply_update(&doc, &bytes).expect("Yjs v1 update must apply cleanly");
    assert_eq!(messages(&doc), vec!["hello from js", "second line"]);
    assert_eq!(grocery(&doc).as_deref(), Some("oat milk"));
}

#[test]
fn writes_yrs_state_fixture_and_round_trips() {
    let doc = Doc::with_client_id(YRS_CLIENT_ID);
    {
        let arr = doc.get_or_insert_array("messages");
        let map = doc.get_or_insert_map("lists");
        let mut txn = doc.transact_mut();
        arr.push_back(&mut txn, "hello from yrs");
        map.insert(&mut txn, "groceries", "oat milk from yrs");
    }
    // Full state: diff against an empty state vector.
    let full = doc.transact().encode_diff_v1(&StateVector::default());

    // Round trip: a fresh doc reads the bytes back, and re-encoding gives the same bytes.
    let back = Doc::new();
    apply_update(&back, &full).unwrap();
    assert_eq!(messages(&back), vec!["hello from yrs"]);
    assert_eq!(grocery(&back).as_deref(), Some("oat milk from yrs"));
    let again = back.transact().encode_diff_v1(&StateVector::default());
    assert_eq!(full, again, "re-encoded state must be byte-identical");
    Update::decode_v1(&full).expect("output must be a valid v1 update");

    // Idempotent write: only touch the file if its content changed.
    let path = fixture("yrs-state.bin");
    let same = std::fs::read(&path).map(|old| old == full).unwrap_or(false);
    if !same {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &full).expect("write yrs-state.bin fixture");
    }
}
