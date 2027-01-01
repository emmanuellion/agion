//! Agion without a window, for a Linux server: docs/SERVEUR.md.

fn main() {
    std::process::exit(agion_lib::remote::main(std::env::args().skip(1).collect()));
}
