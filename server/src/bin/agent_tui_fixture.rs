fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let ["hook", "receive", "--provider", provider] = arguments
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        releashd::test_support::agent_tui_fixture::receive_provider_signal(provider);
        return;
    }
    if arguments.iter().any(|argument| argument == "--version") {
        println!("releash-agent-tui-fixture {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    releashd::test_support::agent_tui_fixture::run_process();
}
