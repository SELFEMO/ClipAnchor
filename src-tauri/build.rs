// 构建脚本：在编译阶段生成 Tauri 上下文、权限清单与平台资源绑定。
// Build script: generates Tauri context, capability manifests, and platform resource bindings at compile time.
fn main() {
    tauri_build::build()
}
