#![cfg_attr(windows, windows_subsystem = "windows")]
fn main() {
    // Hooks always succeed; status collection never changes agent decisions.
    let args: Vec<_> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("hook") {
        if let Some(path) = args.get(2) {
            let _ = pixelferry_agent_status::hook::run(std::path::Path::new(path));
        }
        println!("{{}}");
    }
}
