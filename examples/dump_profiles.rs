// 把内置方案导出成 JSON（备份用）
fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    std::fs::create_dir_all(&out).ok();
    for p in xstreampad::profile::builtin_profiles() {
        let path = std::path::Path::new(&out).join(format!("{}.json", p.id));
        match serde_json::to_string_pretty(&p) {
            Ok(s) => {
                std::fs::write(&path, s).ok();
                println!("{} -> {}", p.name, path.display());
            }
            Err(e) => println!("{} 失败: {e}", p.name),
        }
    }
}
