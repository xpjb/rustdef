# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project Overview

`rustdef` is a CLI tool that generates header-like summaries of Rust crate's public APIs for LLMs. It uses tree-sitter to parse Rust source code and extracts only public items (functions, structs, enums, traits, etc.) while replacing function bodies with semicolons and omitting private fields. This creates a compact, token-efficient representation suitable for LLM context.

## Build and Development Commands

```bash
# Build the project (compiles tree-sitter-rust C grammar via build.rs)
cargo build

# Check for compilation errors without building
cargo check

# Run the tool on a source directory (prints to stdout)
cargo run -- ./src

# Run with output file
cargo run -- <source_directory> <output_file>

# Clean build artifacts
cargo clean
```

## Architecture Overview

### Core Components

- **`src/main.rs`**: Contains all application logic in a single file
- **`build.rs`**: Compiles the tree-sitter-rust grammar from C sources during build
- **`tree-sitter-rust/`**: Git submodule containing C grammar files for tree-sitter

### Key Functions

- **`process_module_from_path()`**: Main recursive entry point that processes a Rust file
- **`process_node()`**: Traverses syntax tree nodes and generates API summaries
- **Item processors**: `process_function()`, `process_struct_or_union()`, `process_enum()`, `process_impl()`, `process_mod()`
- **`is_node_public()`**: Uses tree-sitter queries to detect `pub` visibility modifiers
- **`find_entry_point()`**: Locates crate entry point (lib.rs or main.rs)

### Processing Logic

1. Finds crate entry point (lib.rs or main.rs) in source directory
2. Recursively processes modules starting from entry point
3. For each file, parses with tree-sitter and traverses syntax tree
4. Extracts public items only, replacing function bodies with semicolons
5. Handles both inline modules (`mod foo { ... }`) and external modules (`mod foo;`)
6. Processes impl blocks to include only public methods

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