/// Two programs in one: the MCP itself, and with `--platform wechat --dir …` its helper (what
/// bia-meta and bia_max.py are for the others), which runs agent-wechat's `wx serve`.
fn main() {
    if std::env::args().any(|a| a == "--platform") {
        bia_mcp_meta::wechat::run();
    } else {
        bia_mcp_meta::run(bia_mcp_meta::Platform::Wechat);
    }
}
