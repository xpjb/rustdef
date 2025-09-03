# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project Overview

`rustdef` is a CLI tool that generates file-scoped summaries of Rust source code for LLMs. It processes each `.rs` file independently, using tree-sitter to parse and extract only public items (functions, structs, enums, traits, etc.) while replacing function bodies with semicolons and omitting private fields. Each file's output is clearly labeled with a header, creating a compact, token-efficient representation suitable for LLM context.

## Build and Development Commands

```bash
# Build the project (compiles tree-sitter-rust C grammar via build.rs)
cargo build

# Check for compilation errors without building
cargo check

# Run the tool like cat - accepts multiple files/directories (prints to stdout)
cargo run -- file1.rs file2.rs
cargo run -- src/
cargo run -- src/ tests/ examples/

# Run with output file
cargo run -- file1.rs --output summary.rs
cargo run -- src/ -o output.txt

# Clean build artifacts
cargo clean
```

## Architecture Overview

### Core Components

- **`src/main.rs`**: Contains all application logic in a single file
- **`build.rs`**: Compiles the tree-sitter-rust grammar from C sources during build
- **`tree-sitter-rust/`**: Git submodule containing C grammar files for tree-sitter

### Key Functions

- **`find_rust_files()`**: Recursively discovers all `.rs` files in source directory
- **`process_file()`**: Processes a single file and adds file header
- **`process_node_simplified()`**: Traverses syntax tree nodes and generates API summaries
- **Item processors**: `process_function()`, `process_struct_or_union()`, `process_enum()`, `process_impl()`
- **`is_node_public()`**: Uses tree-sitter queries to detect `pub` visibility modifiers

### Processing Logic

1. Accepts multiple file and directory arguments (like `cat`)
2. For files: validates `.rs` extension and processes directly
3. For directories: recursively finds all `.rs` files
4. Processes each file independently with clear file headers (`// === filename ===`)
5. For each file, parses with tree-sitter and traverses syntax tree
6. Extracts public items only, replacing function bodies with semicolons
7. Handles mod declarations as simple text (no module resolution)
8. Processes impl blocks to include only public methods
9. Skips files with no public items

### Tree-sitter Integration

The project uses tree-sitter-rust for parsing:
- Build script compiles C grammar files (`parser.c`, `scanner.c`) into static library
- Uses tree-sitter queries to detect visibility modifiers
- Processes syntax tree nodes recursively to extract API surface

## Dependencies

- **clap**: Command-line argument parsing with derive macros
- **tree-sitter**: Core parsing engine
- **tree-sitter-rust**: Rust grammar for tree-sitter
- **anyhow**: Error handling
- **cc**: Build-time dependency for compiling C grammar files