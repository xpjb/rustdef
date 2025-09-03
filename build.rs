//! build.rs
//!
//! This build script is responsible for compiling the tree-sitter Rust grammar
//! from its C source files. The `tree-sitter` crate requires this native
//! library to be available at compile time so it can be linked into the final
//! executable. This allows our Rust code to call into the grammar's parsing functions.

use std::path::PathBuf;

fn main() {
    // The path to the C source code of the tree-sitter Rust grammar.
    // We expect this to be available via a git submodule in the `tree-sitter-rust` directory.
    let src_dir: PathBuf = ["tree-sitter-rust", "src"].iter().collect();

    // Use the `cc` crate to compile the C sources into a static library.
    cc::Build::new()
        .include(&src_dir)
        .file(src_dir.join("parser.c"))
        .file(src_dir.join("scanner.c"))
        // We are disabling all warnings from the C compiler for the grammar files,
        // as we don't control this code and they can be noisy.
        .warnings(false)
        .compile("tree_sitter_rust");

    // Tell Cargo to rerun this build script if the grammar source files change.
    // This ensures that we always have the latest version of the grammar compiled.
    println!("cargo:rerun-if-changed=tree-sitter-rust/src/parser.c");
    println!("cargo:rerun-if-changed=tree-sitter-rust/src/scanner.c");
    println!("cargo:rerun-if-changed=tree-sitter-rust/src/tree_sitter/parser.h");
}

