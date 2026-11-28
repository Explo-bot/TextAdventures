//! Rende disponibili al programma il numero di build (file `BUILD`,
//! incrementato da `strumenti/pacchetto.sh`) e la data di compilazione.

fn main() {
    println!("cargo:rerun-if-changed=BUILD");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=src");
    let build = std::fs::read_to_string("BUILD").unwrap_or_default();
    let build = build.trim();
    assert!(
        !build.is_empty() && build.chars().all(|c| c.is_ascii_digit()),
        "il file BUILD deve contenere un numero"
    );
    println!("cargo:rustc-env=AVVENTURA_BUILD={build}");
    println!(
        "cargo:rustc-env=AVVENTURA_DATA={}",
        chrono::Local::now().format("%Y-%m-%d")
    );
}
