use std::io;
use std::process::ExitCode;

fn main() -> ExitCode {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let stderr = io::stderr();
    let code = bmir_cli::run_from(
        std::env::args_os(),
        stdin.lock(),
        stdout.lock(),
        stderr.lock(),
    );
    ExitCode::from(code)
}
