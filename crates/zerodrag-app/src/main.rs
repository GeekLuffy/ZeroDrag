use zerodrag_core::AgentMode;
use zerodrag_llm::default_presets;
use zerodrag_win::init_dpi_awareness;

#[tokio::main]
async fn main() {
    init_dpi_awareness();
    let mode = AgentMode::default();
    let presets = default_presets();
    println!(
        "ZeroDrag initialized (mode={mode:?}, providers={})",
        presets.len()
    );
}
