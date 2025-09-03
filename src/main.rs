//! src/main.rs
//!
//! This file contains the core logic for the `rustdef` command-line tool.
//! It uses `clap` for argument parsing and `tree-sitter` for Rust code analysis.
//! The tool processes each .rs file independently, extracting public API summaries
//! with clear file headers. Function bodies are replaced with semicolons and private
//! fields are omitted, creating a compact representation suitable for LLM context.

use anyhow::{Context, Result};
use clap::Parser as ClapParser;
use std::collections::HashSet;
use std::fs;
use std::io::{stdout, Write};
use std::path::{Path, PathBuf};
use tree_sitter::{Language, Node, Parser, Query, QueryCursor, StreamingIterator};




// Expose the C functions from the compiled tree-sitter-rust library.
// This allows us to get the Rust language grammar for the parser.
extern "C" {
    fn tree_sitter_rust() -> Language;
}

/// A command-line tool to generate header-like definition files from Rust source files,
/// processing each .rs file independently and summarizing public APIs for LLM context.
#[derive(ClapParser, Debug)]
#[command(author, version, about, long_about = None)]
struct Cli {
    /// Rust source files or directories to process
    #[arg(value_name = "FILES", required = true)]
    files: Vec<PathBuf>,

    /// Optional path to write the output file. Prints to stdout if omitted.
    #[arg(short, long, value_name = "OUTPUT_FILE")]
    output: Option<PathBuf>,
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    let mut parser = initialize_parser()?;
    
    // Collect all .rs files from the provided paths
    let mut rust_files = Vec::new();
    for path in &cli.files {
        if path.is_file() {
            // Single file - check if it's a .rs file
            if path.extension().and_then(|s| s.to_str()) == Some("rs") {
                rust_files.push(path.clone());
            } else {
                anyhow::bail!("{} is not a Rust source file (.rs)", path.display());
            }
        } else if path.is_dir() {
            // Directory - find all .rs files
            let mut dir_files = find_rust_files(path)?;
            rust_files.append(&mut dir_files);
        } else {
            anyhow::bail!("Path does not exist: {}", path.display());
        }
    }
    
    if rust_files.is_empty() {
        anyhow::bail!("No .rs files found in the specified paths");
    }

    // Process each .rs file independently
    let mut output = String::new();
    for file_path in rust_files {
        let file_output = process_file(&file_path, &mut parser)?;
        if !file_output.is_empty() {
            output.push_str(&file_output);
            output.push_str("\n\n");
        }
    }

    // Write the result to the specified output file or to standard output.
    if let Some(output_path) = &cli.output {
        fs::write(output_path, output.trim_end())
            .with_context(|| format!("Failed to write to output file: {}", output_path.display()))?;
        println!("Successfully generated header file at: {}", output_path.display());
    } else {
        let mut handle = stdout().lock();
        handle.write_all(output.trim_end().as_bytes())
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

/// Recursively finds all .rs files in the given directory.
fn find_rust_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut rust_files = Vec::new();
    find_rust_files_recursive(dir, &mut rust_files)?;
    rust_files.sort(); // Consistent ordering
    Ok(rust_files)
}

/// Helper function to recursively traverse directories and collect .rs files.
fn find_rust_files_recursive(dir: &Path, rust_files: &mut Vec<PathBuf>) -> Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    
    // Load .gitignore patterns if available
    let gitignore_patterns = load_gitignore_patterns(dir);
    
    let entries = fs::read_dir(dir)
        .with_context(|| format!("Failed to read directory: {}", dir.display()))?;
    
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        
        // Skip hidden files/directories
        if file_name.starts_with('.') {
            continue;
        }
        
        // Skip common build/cache directories
        if matches!(file_name, "target" | "node_modules" | "__pycache__" | "build" | "dist") {
            continue;
        }
        
        // Check against .gitignore patterns
        if is_gitignored(&path, dir, &gitignore_patterns) {
            continue;
        }
        
        if path.is_dir() {
            find_rust_files_recursive(&path, rust_files)?;
        } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
            rust_files.push(path);
        }
    }
    
    Ok(())
}

/// Load .gitignore patterns from the directory if it exists.
fn load_gitignore_patterns(dir: &Path) -> HashSet<String> {
    let mut patterns = HashSet::new();
    let gitignore_path = dir.join(".gitignore");
    
    if let Ok(content) = fs::read_to_string(&gitignore_path) {
        for line in content.lines() {
            let line = line.trim();
            // Skip comments and empty lines
            if !line.is_empty() && !line.starts_with('#') {
                patterns.insert(line.to_string());
            }
        }
    }
    
    patterns
}

/// Check if a path should be ignored based on .gitignore patterns.
fn is_gitignored(path: &Path, base_dir: &Path, patterns: &HashSet<String>) -> bool {
    if patterns.is_empty() {
        return false;
    }
    
    // Get relative path from base directory
    let relative_path = match path.strip_prefix(base_dir) {
        Ok(p) => p,
        Err(_) => return false,
    };
    
    let path_str = relative_path.to_string_lossy();
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    
    // Simple pattern matching - check exact matches and basic glob patterns
    for pattern in patterns {
        if pattern == &path_str 
            || pattern == file_name 
            || (pattern.ends_with('/') && path_str.starts_with(pattern))
            || (pattern.starts_with('/') && path_str == &pattern[1..])
            || (pattern.contains('*') && simple_glob_match(pattern, &path_str))
        {
            return true;
        }
    }
    
    false
}

/// Simple glob matching for basic patterns like *.tmp, target/*, etc.
fn simple_glob_match(pattern: &str, path: &str) -> bool {
    if pattern.ends_with("/*") {
        let prefix = &pattern[..pattern.len() - 2];
        return path.starts_with(prefix) && path[prefix.len()..].contains('/');
    }
    
    if pattern.starts_with("*.") {
        let suffix = &pattern[1..];
        return path.ends_with(suffix);
    }
    
    if pattern.ends_with('*') {
        let prefix = &pattern[..pattern.len() - 1];
        return path.starts_with(prefix);
    }
    
    false
}

/// Processes a single Rust file, generating a header with public API summary.
fn process_file(file_path: &Path, parser: &mut Parser) -> Result<String> {
    let source_code = fs::read_to_string(file_path)
        .with_context(|| format!("Failed to read source file: {}", file_path.display()))?;

    let tree = parser
        .parse(&source_code, None)
        .ok_or_else(|| anyhow::anyhow!("Tree-sitter failed to parse the file."))?;

    // Use the file path as-is for the header
    let file_name = file_path.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("unknown");

    let content = process_node_simplified(tree.root_node(), &source_code)?;
    
    if content.trim().is_empty() {
        return Ok(String::new());
    }

    Ok(format!("// === {} ===\n{}", file_name, content))
}

/// Simplified processing function for file-scoped analysis.
fn process_node_simplified(node: Node, source: &str) -> Result<String> {
    let mut items = Vec::new();
    let mut current_comment_group = Vec::new();
    let source_bytes = source.as_bytes();

    for child in node.children(&mut node.walk()) {
        // Check if an item is public. Crate-level comments/attributes are always included.
        let is_public = is_node_public(child, source);
        let is_crate_level_meta = matches!(child.kind(), "line_comment" | "doc_comment" | "attribute_item")
            && child.utf8_text(source_bytes)?.starts_with("//!")
            || child.utf8_text(source_bytes)?.starts_with("/**!")
            || child.utf8_text(source_bytes)?.starts_with("#![");

        if is_public || is_crate_level_meta {
            match child.kind() {
                "doc_comment" | "line_comment" | "attribute_item" if is_crate_level_meta => {
                    // Group consecutive crate-level comments together
                    let comment_text = child.utf8_text(source_bytes)?.trim_end().to_string();
                    // Skip empty crate comments (just "//!")
                    if comment_text.trim() != "//!" {
                        current_comment_group.push(comment_text);
                    }
                }
                _ => {
                    // If we have accumulated comments, add them as a group
                    if !current_comment_group.is_empty() {
                        items.push(current_comment_group.join("\n"));
                        current_comment_group.clear();
                    }
                    
                    // Process the current item
                    match child.kind() {
                        "function_item" => {
                            items.push(process_function(child, source));
                        }
                        "struct_item" | "union_item" => {
                            items.push(process_struct_or_union(child, source, 0));
                        }
                        "enum_item" => {
                            items.push(process_enum(child, source, 0));
                        }
                        "trait_item" | "const_item" | "static_item" | "type_item" | "macro_definition" => {
                            items.push(child.utf8_text(source_bytes)?.to_string());
                        }
                        "use_declaration" => {
                            items.push(child.utf8_text(source_bytes)?.to_string());
                        }
                        "mod_item" => {
                            // For file-scoped processing, just output the mod declaration
                            items.push(child.utf8_text(source_bytes)?.to_string());
                        }
                        "impl_item" => {
                            let processed_impl = process_impl(child, source, 0);
                            if !processed_impl.is_empty() {
                                 items.push(processed_impl);
                            }
                        }
                         _ => {}
                    }
                }
            }
        } else if child.kind() == "impl_item" {
            // Flush any accumulated comments first
            if !current_comment_group.is_empty() {
                items.push(current_comment_group.join("\n"));
                current_comment_group.clear();
            }
            
            // Re-check for impl items that aren't marked `pub` but contain `pub` methods.
            let processed_impl = process_impl(child, source, 0);
            if !processed_impl.is_empty() {
                items.push(processed_impl);
            }
        }
    }

    // Don't forget any remaining comment group at the end
    if !current_comment_group.is_empty() {
        items.push(current_comment_group.join("\n"));
    }

    Ok(items.join("\n"))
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


