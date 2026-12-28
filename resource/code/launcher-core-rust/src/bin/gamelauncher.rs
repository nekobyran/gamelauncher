//! GameLauncher AI CLI entry point.
//!
//! The binary only forwards machine-readable commands to the real local
//! automation server owned by the running GameLauncher application; it never
//! implements a second launch path. It is also the Ainavol plugin worker: with
//! no arguments and a pipe on stdin it speaks the Ainavol binary RPC framing.

use std::io::{self, IsTerminal, Read, Write};

use gamelaucher_core::automation;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let stdin_is_terminal = io::stdin().is_terminal();

    let mut stdin = io::stdin().lock();
    let mut stdout = io::stdout().lock();
    let mut stderr = io::stderr().lock();

    let code = automation::run(
        args,
        stdin_is_terminal,
        &mut stdin as &mut dyn Read,
        &mut stdout as &mut dyn Write,
        &mut stderr as &mut dyn Write,
    );
    let _ = stdout.flush();
    let _ = stderr.flush();
    std::process::exit(code);
}
