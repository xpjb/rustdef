//! src/main.rs
//!
//! This file contains the core logic for the `rust-header-gen` command-line tool.
//! It uses `clap` for argument parsing and `tree-sitter` for Rust code analysis.
//! The main goal is to traverse a Rust crate's source directory, parse each file,
//! and extract a summary of the public API surface. This summary replaces function
//! bodies with semicolons and omits private fields from structs, enums, and unions,
//! making it a compact, token-efficient representation for LLMs.

use anyhow::{bail, Context, Result};
use clap::Parser as ClapParser;
use std::fs;
use std::io::{stdout, Write};
use std::path::{Path, PathBuf};
use tree_sitter::{Language, Node, Parser, Query, QueryCursor, StreamingIterator};


pub struct test {
    pub a: i32,
    b: f32,
}
pub const A: i32 = 69;
pub fn le_a() -> i32 {
    69
}


// Expose the C functions from the compiled tree-sitter-rust library.
// This allows us to get the Rust language grammar for the parser.
extern "C" {
    fn tree_sitter_rust() -> Language;
}

/// A command-line tool to generate a header-like definition file from a Rust crate,
/// summarizing its public API for LLM context.
#[derive(ClapParser, Debug)]
#[command(author, version, about, long_about = None)]
struct Cli {
    /// The path to the crate's source directory (e.g., ./my-project/src)
    #[arg(value_name = "SOURCE_DIR")]
    source_dir: PathBuf,

    /// Optional path to write the output file. Prints to stdout if omitted.
    #[arg(value_name = "OUTPUT_FILE")]
    output_file: Option<PathBuf>,
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    // Validate that the source directory exists and is a directory.
    if !cli.source_dir.is_dir() {
        bail!(
            "Source directory not found or is not a directory: {}",
            cli.source_dir.display()
        );
    }

    // Determine the crate's entry point (lib.rs or main.rs).
    let entry_point = find_entry_point(&cli.source_dir)?;
    let mut parser = initialize_parser()?;

    // Recursively process the crate starting from the entry point.
    let output = process_module_from_path(&entry_point, &mut parser)
        .context("Failed to process the crate")?;

    // Write the result to the specified output file or to standard output.
    if let Some(output_path) = cli.output_file {
        fs::write(&output_path, output)
            .with_context(|| format!("Failed to write to output file: {}", output_path.display()))?;
        println!("Successfully generated header file at: {}", output_path.display());
    } else {
        let mut handle = stdout().lock();
        handle.write_all(output.as_bytes())
            .context("Failed to write to stdout")?;
    }

    Ok(())
}

/// Initializes the tree-sitter parser with the Rust grammar.
fn initialize_parser() -> Result<Parser> {
    let mut parser = Parser::new();
    let language = unsafe { tree_sitter_rust() };
    parser
        .set_language(&language)
        .context("Failed to set language for tree-sitter parser")?;
    Ok(parser)
}

/// Finds the entry point of the crate within the source directory.
/// A crate's entry point is either `lib.rs` (for libraries) or `main.rs` (for binaries).
fn find_entry_point(source_dir: &Path) -> Result<PathBuf> {
    let lib_rs = source_dir.join("lib.rs");
    if lib_rs.exists() {
        return Ok(lib_rs);
    }
    let main_rs = source_dir.join("main.rs");
    if main_rs.exists() {
        return Ok(main_rs);
    }
    bail!(
        "Could not find crate entry point (lib.rs or main.rs) in {}",
        source_dir.display()
    );
}

/// Recursively processes a Rust module from a given file path.
/// This is the main recursive function of the tool.
fn process_module_from_path(file_path: &Path, parser: &mut Parser) -> Result<String> {
    let source_code = fs::read_to_string(file_path)
        .with_context(|| format!("Failed to read source file: {}", file_path.display()))?;

    let tree = parser
        .parse(&source_code, None)
        .ok_or_else(|| anyhow::anyhow!("Tree-sitter failed to parse the file."))?;

    let parent_dir = file_path.parent().unwrap_or_else(|| Path::new("."));

    process_node(
        tree.root_node(),
        &source_code,
        parent_dir,
        parser,
        0,
    )
}

/// Processes a single node in the syntax tree and generates the API summary string.
fn process_node(
    node: Node,
    source: &str,
    current_dir: &Path,
    parser: &mut Parser,
    indent: usize,
) -> Result<String> {
    let mut output = String::new();
    let source_bytes = source.as_bytes();

    for child in node.children(&mut node.walk()) {
        let indentation = " ".repeat(indent);
        // Check if an item is public. Crate-level comments/attributes are always included.
        let is_public = is_node_public(child, source);
        let is_crate_level_meta = matches!(child.kind(), "line_comment" | "doc_comment" | "attribute_item")
            && child.utf8_text(source_bytes)?.starts_with("//!")
            || child.utf8_text(source_bytes)?.starts_with("/**!")
            || child.utf8_text(source_bytes)?.starts_with("#![");

        if is_public || is_crate_level_meta {
            match child.kind() {
                "function_item" => {
                    output.push_str(&indentation);
                    output.push_str(&process_function(child, source));
                    output.push_str("\n\n");
                }
                "struct_item" | "union_item" => {
                    output.push_str(&indentation);
                    output.push_str(&process_struct_or_union(child, source, indent));
                    output.push_str("\n\n");
                }
                "enum_item" => {
                    output.push_str(&indentation);
                    output.push_str(&process_enum(child, source, indent));
                    output.push_str("\n\n");
                }
                "trait_item" | "const_item" | "static_item" | "type_item" | "macro_definition" => {
                    output.push_str(&indentation);
                    output.push_str(child.utf8_text(source_bytes)?);
                    output.push_str("\n\n");
                }
                "use_declaration" => { // Already filtered for `pub use` by is_public check
                    output.push_str(&indentation);
                    output.push_str(child.utf8_text(source_bytes)?);
                    output.push_str("\n");
                }
                "mod_item" => {
                    output.push_str(&indentation);
                    output.push_str(&process_mod(child, source, current_dir, parser, indent)?);
                    output.push_str("\n\n");
                }
                "impl_item" => { // Impl blocks need special handling as they are not `pub` themselves
                    let processed_impl = process_impl(child, source, indent);
                    if !processed_impl.is_empty() {
                         output.push_str(&indentation);
                         output.push_str(&processed_impl);
                         output.push_str("\n\n");
                    }
                }
                // Also process top-level doc comments and attributes that are not attached to an item
                "doc_comment" | "line_comment" | "attribute_item" if is_crate_level_meta => {
                    output.push_str(child.utf8_text(source_bytes)?);
                    output.push_str("\n");
                }
                 _ => {}
            }
        } else if child.kind() == "impl_item" {
            // Re-check for impl items that aren't marked `pub` but contain `pub` methods.
            let processed_impl = process_impl(child, source, indent);
            if !processed_impl.is_empty() {
                output.push_str(&indentation);
                output.push_str(&processed_impl);
                output.push_str("\n\n");
            }
        }
    }

    Ok(output.trim_end().to_string())
}

/// Processes a function item, retaining its signature and replacing the body with a semicolon.
fn process_function(node: Node, source: &str) -> String {
    // Find the function body (a `block` node) and get its start position.
    if let Some(body) = node.child_by_field_name("body") {
        let start = node.start_byte();
        let end = body.start_byte();
        // Extract the signature from the start of the function up to the body.
        let signature = &source[start..end];
        format!("{};", signature.trim_end())
    } else {
        // Function has no body (e.g., in a trait), so just return its text.
        node.utf8_text(source.as_bytes()).unwrap_or("").to_string()
    }
}

/// Processes a struct or union, keeping only public fields.
fn process_struct_or_union(node: Node, source: &str, indent: usize) -> String {
    let body_node = node.child_by_field_name("body").unwrap(); // field_declaration_list
    let header = &source[node.start_byte()..body_node.start_byte()];
    let mut result = header.to_string();
    result.push_str("{\n");

    for field in body_node.children(&mut body_node.walk()) {
        if field.kind() == "field_declaration" && is_node_public(field, source) {
            result.push_str(&" ".repeat(indent + 4));
            result.push_str(field.utf8_text(source.as_bytes()).unwrap());
            result.push_str("\n");
        }
    }
    result.push_str(&" ".repeat(indent));
    result.push('}');
    result
}

/// Processes an enum, keeping only public variants and fields within variants.
fn process_enum(node: Node, source: &str, indent: usize) -> String {
    let body_node = node.child_by_field_name("body").unwrap(); // enum_variant_list
    let header = &source[node.start_byte()..body_node.start_byte()];
    let mut result = header.to_string();
    result.push_str("{\n");

    for variant in body_node.children(&mut body_node.walk()) {
        if variant.kind() == "enum_variant" {
             result.push_str(&" ".repeat(indent + 4));
             result.push_str(variant.utf8_text(source.as_bytes()).unwrap());
             result.push_str(",\n");
        }
    }

    result.push_str(&" ".repeat(indent));
    result.push('}');
    result
}

/// Processes an `impl` block, keeping the header and only public methods inside.
/// Returns an empty string if the impl contains no public methods.
fn process_impl(node: Node, source: &str, indent: usize) -> String {
    let body_node = node.child_by_field_name("body").unwrap(); // associated_item_list
    let header = &source[node.start_byte()..body_node.start_byte()];
    let mut methods_output = String::new();

    for item in body_node.children(&mut body_node.walk()) {
        if item.kind() == "function_item" && is_node_public(item, source) {
            methods_output.push_str(&" ".repeat(indent + 4));
            methods_output.push_str(&process_function(item, source));
            methods_output.push_str("\n");
        }
    }
    // Only return the impl block if it contains at least one public method.
    if !methods_output.is_empty() {
        format!(
            "{} {{\n{}{}}}",
            header.trim(),
            methods_output,
            " ".repeat(indent)
        )
    } else {
        String::new()
    }
}

/// Processes a module item, handling both inline and file-based modules.
fn process_mod(
    node: Node,
    source: &str,
    current_dir: &Path,
    parser: &mut Parser,
    indent: usize,
) -> Result<String> {
    let source_bytes = source.as_bytes();
    let name_node = node.child_by_field_name("name").unwrap();
    let mod_name = name_node.utf8_text(source_bytes)?;

    if let Some(body_node) = node.child_by_field_name("body") {
        // Inline module: `mod foo { ... }`
        let inner_content = process_node(body_node, source, current_dir, parser, indent + 4)?;
        Ok(format!(
            "pub mod {} {{\n{}\n{}}}",
            mod_name,
            inner_content,
            " ".repeat(indent)
        ))
    } else {
        // External module: `mod foo;`
        let mut path_buf = current_dir.join(mod_name);
        // Try `mod_name.rs` first, then `mod_name/mod.rs`.
        path_buf.set_extension("rs");
        if !path_buf.exists() {
            path_buf.set_extension("");
            path_buf.push("mod.rs");
        }

        if path_buf.exists() {
            let inner_content = process_module_from_path(&path_buf, parser)?;
            let indented_content = inner_content
                .lines()
                .map(|line| format!("{}{}", " ".repeat(indent + 4), line))
                .collect::<Vec<_>>()
                .join("\n");

            Ok(format!(
                "pub mod {} {{\n{}\n{}}}",
                mod_name,
                indented_content,
                " ".repeat(indent)
            ))
        } else {
            // If the file can't be found, just output the declaration as-is.
            Ok(node.utf8_text(source_bytes)?.to_string())
        }
    }
}

/// Checks if a syntax tree node has a `pub` visibility modifier.
fn is_node_public(node: Node, source: &str) -> bool {
    // Find the 'visibility_modifier' child, if it exists.
    // The query `(visibility_modifier) @vis` is a more robust way to find it.
    let language = unsafe { tree_sitter_rust() };
    let query_str = "(visibility_modifier) @vis";
    let query = Query::new(&language, query_str).expect("Failed to create tree-sitter query");
    let mut cursor = QueryCursor::new();

    let mut matches = cursor.matches(&query, node, source.as_bytes());
    // In newer tree-sitter versions, `matches` is not an iterator. We use a while let loop.
    while let Some(m) = matches.next() {
        for capture in m.captures {
            // Check if the text of the visibility modifier starts with "pub".
            // This handles `pub`, `pub(crate)`, `pub(in super)`, etc.
            if capture
                .node
                .utf8_text(source.as_bytes())
                .unwrap_or("")
                .starts_with("pub")
            {
                return true;
            }
        }
    }
    false
}


