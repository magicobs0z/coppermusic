//! 清单契约：module.json 的 backend.methods 必须与 player-rpc 的方法表逐项一致。

use serde_json::Value;

const MANIFEST: &str = include_str!("../../../../../module.json");

fn manifest() -> Value {
    serde_json::from_str(MANIFEST).expect("module.json 不是合法 JSON")
}

#[test]
fn backend_methods_match_the_rpc_table_exactly() {
    let manifest = manifest();
    let declared: Vec<&str> = manifest["backend"]["methods"]
        .as_array()
        .expect("backend.methods 必须是数组")
        .iter()
        .map(|value| value.as_str().expect("方法名必须是字符串"))
        .collect();
    assert_eq!(declared, player_rpc::METHODS);
}

#[test]
fn manifest_declares_the_native_backend_contract() {
    let manifest = manifest();
    assert_eq!(manifest["schema_version"], "4");
    assert_eq!(manifest["id"], "copper-lamp.player");
    assert_eq!(manifest["license"], "GPL-3.0-or-later");
    assert_eq!(manifest["backend"]["kind"], "native");
    assert_eq!(manifest["backend"]["ipc_version"], 1);
    assert_eq!(
        manifest["backend"]["entrypoints"]["windows-x86_64"],
        "backend/copper-player-backend.exe"
    );
    let capabilities: Vec<&str> = manifest["backend"]["capabilities"]
        .as_array()
        .expect("capabilities 必须是数组")
        .iter()
        .map(|value| value.as_str().expect("能力名必须是字符串"))
        .collect();
    assert_eq!(capabilities, ["game:inject", "theme:read"]);
    assert_eq!(manifest["frontend"]["sdk_version"], 1);
}
