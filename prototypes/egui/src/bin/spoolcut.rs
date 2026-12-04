fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    spoolcut_egui_prototype::cli::run(&args)
}
