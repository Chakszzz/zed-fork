use serde_json::{Map, Value};

const MAX_RECURSION_DEPTH: usize = 3;
const MAX_STRUCTURED_ENTRIES: usize = 40;
const MIN_GREP_LINES: usize = 2;
const MAX_DIFF_LINES_PER_FILE: usize = 200;
const MAX_FILE_LIST_ITEMS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ParsedToolOutput {
    CommandExecution(ParsedCommandExecution),
    McpResult(ParsedMcpResult),
    SearchMatches(Vec<ParsedSearchMatch>),
    UnifiedDiff(ParsedUnifiedDiff),
    LinkResults(Vec<ParsedLinkResult>),
    Error(ParsedErrorOutput),
    StructuredData(ParsedStructuredNode),
    PlainText(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedUnifiedDiff {
    pub files: Vec<ParsedDiffFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct ParsedDiffFile {
    pub header: Option<String>,
    pub lines: Vec<ParsedDiffLine>,
    pub additions: usize,
    pub deletions: usize,
    pub truncated_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedDiffLine {
    pub kind: ParsedDiffLineKind,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ParsedDiffLineKind {
    FileHeader,
    HunkHeader,
    Addition,
    Deletion,
    Context,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct ParsedCommandExecution {
    pub command: Option<String>,
    pub stdout: Option<String>,
    pub stderr: Option<String>,
    pub exit_code: Option<i64>,
    pub duration_ms: Option<u64>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct ParsedMcpResult {
    pub is_error: bool,
    pub error_message: Option<String>,
    pub text_blocks: Vec<String>,
    pub nested_output: Option<Box<ParsedToolOutput>>,
    pub structured_content: Option<ParsedStructuredNode>,
    pub links: Vec<ParsedLinkResult>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedSearchMatch {
    pub path: String,
    pub line: Option<u32>,
    pub column: Option<u32>,
    pub snippet: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedLinkResult {
    pub title: String,
    pub url: String,
    pub snippet: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedErrorOutput {
    pub title: Option<String>,
    pub code: Option<String>,
    pub message: String,
    pub details: Option<ParsedStructuredNode>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ParsedStructuredNode {
    Scalar(ParsedScalar),
    List {
        items: Vec<ParsedStructuredNode>,
        truncated_count: usize,
    },
    Object {
        entries: Vec<(String, ParsedStructuredNode)>,
        truncated_count: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ParsedScalar {
    Null,
    Bool(bool),
    Number(String),
    String(String),
}

impl ParsedStructuredNode {
    pub(crate) fn from_value(value: &Value) -> Self {
        Self::from_value_with_depth(value, 0)
    }

    fn from_value_with_depth(value: &Value, depth: usize) -> Self {
        match value {
            Value::Null => Self::Scalar(ParsedScalar::Null),
            Value::Bool(flag) => Self::Scalar(ParsedScalar::Bool(*flag)),
            Value::Number(number) => Self::Scalar(ParsedScalar::Number(number.to_string())),
            Value::String(text) => Self::Scalar(ParsedScalar::String(text.clone())),
            Value::Array(items) => {
                if depth >= 6 {
                    return Self::Scalar(ParsedScalar::String(format!("[{} items]", items.len())));
                }
                let truncated_count = items.len().saturating_sub(MAX_STRUCTURED_ENTRIES);
                let parsed_items = items
                    .iter()
                    .take(MAX_STRUCTURED_ENTRIES)
                    .map(|item| Self::from_value_with_depth(item, depth + 1))
                    .collect();
                Self::List {
                    items: parsed_items,
                    truncated_count,
                }
            }
            Value::Object(map) => {
                if depth >= 6 {
                    return Self::Scalar(ParsedScalar::String(format!("{{{} fields}}", map.len())));
                }
                let truncated_count = map.len().saturating_sub(MAX_STRUCTURED_ENTRIES);
                let entries = map
                    .iter()
                    .take(MAX_STRUCTURED_ENTRIES)
                    .map(|(key, entry_value)| {
                        (
                            key.clone(),
                            Self::from_value_with_depth(entry_value, depth + 1),
                        )
                    })
                    .collect();
                Self::Object {
                    entries,
                    truncated_count,
                }
            }
        }
    }
}

pub(crate) fn parse_raw_output(value: &Value) -> Option<ParsedToolOutput> {
    parse_value_inner(value, 0)
}

pub(crate) fn parse_json_text(text: &str) -> Option<ParsedToolOutput> {
    parse_string_output(text, 0)
}

pub(crate) fn format_property_key(raw_key: &str) -> String {
    let mut words = Vec::new();
    let mut current_word = String::new();
    let mut previous_was_lower = false;

    for character in raw_key.chars() {
        if character == '_' || character == '-' || character == '.' || character.is_whitespace() {
            if !current_word.is_empty() {
                words.push(capitalize_word(&current_word));
                current_word.clear();
            }
            previous_was_lower = false;
            continue;
        }

        if character.is_uppercase() && previous_was_lower && !current_word.is_empty() {
            words.push(capitalize_word(&current_word));
            current_word.clear();
        }
        previous_was_lower = character.is_lowercase();
        current_word.push(character);
    }

    if !current_word.is_empty() {
        words.push(capitalize_word(&current_word));
    }

    if words.is_empty() {
        raw_key.to_string()
    } else {
        words.join(" ")
    }
}

fn capitalize_word(word: &str) -> String {
    let mut characters = word.chars();
    let Some(first_character) = characters.next() else {
        return String::new();
    };
    let mut formatted = String::new();
    for upper in first_character.to_uppercase() {
        formatted.push(upper);
    }
    for remaining in characters {
        for lower in remaining.to_lowercase() {
            formatted.push(lower);
        }
    }
    formatted
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct ToolInputMetadata {
    pub summary: Option<String>,
    pub action_in_progress: Option<String>,
    pub explicit_summary: Option<String>,
    pub explicit_action: Option<String>,
    pub command: Option<String>,
    pub working_dir: Option<String>,
}

pub(crate) fn extract_tool_input_metadata(raw_input: &Value) -> ToolInputMetadata {
    let owned_map;
    let map = match raw_input {
        Value::Object(map) => map,
        Value::String(text) => {
            let candidate = unwrap_code_fence(text);
            let Ok(Value::Object(parsed)) = serde_json::from_str::<Value>(candidate) else {
                return ToolInputMetadata::default();
            };
            owned_map = parsed;
            &owned_map
        }
        _ => return ToolInputMetadata::default(),
    };

    let explicit_summary = first_normalized_label(map, &["toolSummary", "tool_summary"]);
    let explicit_action = first_normalized_label(map, &["toolAction", "tool_action"]);
    let description_summary = map
        .get("description")
        .and_then(Value::as_str)
        .filter(|text| {
            let trimmed = text.trim();
            !trimmed.is_empty() && !trimmed.contains('\n') && trimmed.chars().count() <= 140
        })
        .and_then(normalize_single_line_label);
    let summary = explicit_summary
        .clone()
        .or_else(|| first_normalized_label(map, &["summary"]))
        .or(description_summary)
        .or_else(|| explicit_action.clone());
    let action_in_progress = explicit_action.clone().or_else(|| summary.clone());
    let command = first_command_field(map, &["CommandLine", "command_line", "command", "cmd"]);
    let working_dir = first_normalized_label(map, &["Cwd", "cwd", "working_dir", "workingDirectory"]);

    ToolInputMetadata {
        summary,
        action_in_progress,
        explicit_summary,
        explicit_action,
        command,
        working_dir,
    }
}

pub(crate) fn extract_exit_code(raw_output: &Value) -> Option<i64> {
    match parse_raw_output(raw_output)? {
        ParsedToolOutput::CommandExecution(command) => command.exit_code,
        ParsedToolOutput::McpResult(mcp) => match mcp.nested_output.as_deref() {
            Some(ParsedToolOutput::CommandExecution(command)) => command.exit_code,
            _ => None,
        },
        _ => None,
    }
}

pub(crate) fn unwrap_code_fence(text: &str) -> &str {
    let trimmed = text.trim();
    strip_single_code_fence(trimmed)
        .map(|inner| inner.trim_matches(|character| character == '\r' || character == '\n'))
        .unwrap_or(trimmed)
}

fn first_normalized_label(map: &Map<String, Value>, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(value) = map.get(*key).and_then(Value::as_str)
            && let Some(normalized) = normalize_single_line_label(value)
        {
            return Some(normalized);
        }
    }
    None
}

fn first_command_field(map: &Map<String, Value>, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(command) = map.get(*key).and_then(value_to_command_string) {
            return Some(command);
        }
    }
    None
}

fn normalize_single_line_label(raw: &str) -> Option<String> {
    let joined = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if joined.is_empty() {
        return None;
    }
    if joined.chars().count() > 160 {
        let mut truncated: String = joined.chars().take(159).collect();
        truncated.push('…');
        Some(truncated)
    } else {
        Some(joined)
    }
}

fn strip_single_code_fence(text: &str) -> Option<&str> {
    let without_open = text.strip_prefix("```")?;
    let (info_line, body) = without_open.split_once('\n')?;
    let language = info_line.trim();
    if !language.is_empty()
        && !language
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '-' || character == '_')
    {
        return None;
    }
    let inner = body.strip_suffix("```")?;
    if !inner.is_empty() && !inner.ends_with('\n') {
        return None;
    }
    // Only a fence at the start of a line closes the block; backticks inside JSON strings
    // (e.g. markdown embedded in a tool result) must not be mistaken for a second block.
    if inner
        .lines()
        .any(|line| line.trim_start().starts_with("```"))
    {
        return None;
    }
    Some(inner)
}

fn parse_value_inner(value: &Value, depth: usize) -> Option<ParsedToolOutput> {
    if depth > MAX_RECURSION_DEPTH {
        return Some(ParsedToolOutput::StructuredData(
            ParsedStructuredNode::from_value(value),
        ));
    }

    match value {
        Value::Null => None,
        Value::Bool(flag) => Some(ParsedToolOutput::PlainText(flag.to_string())),
        Value::Number(number) => Some(ParsedToolOutput::PlainText(number.to_string())),
        Value::String(text) => parse_string_output(text, depth),
        Value::Object(map) => Some(parse_object_output(map, depth)),
        Value::Array(items) => Some(parse_array_output(items, depth)),
    }
}

fn parse_string_output(text: &str, depth: usize) -> Option<ParsedToolOutput> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }

    let unwrapped = strip_single_code_fence(trimmed).unwrap_or(trimmed);
    let candidate = unwrapped.trim();
    if depth < MAX_RECURSION_DEPTH {
        if (candidate.starts_with('{') && candidate.ends_with('}'))
            || (candidate.starts_with('[') && candidate.ends_with(']'))
        {
            if let Ok(parsed_value) = serde_json::from_str::<Value>(candidate) {
                return parse_value_inner(&parsed_value, depth + 1);
            }
        }
        if candidate.starts_with('"') && candidate.ends_with('"') {
            if let Ok(unescaped) = serde_json::from_str::<String>(candidate) {
                return parse_string_output(&unescaped, depth + 1);
            }
        }
    }

    if let Some(diff) = parse_unified_diff(candidate) {
        return Some(ParsedToolOutput::UnifiedDiff(diff));
    }

    if let Some(matches) = parse_multiline_grep_output(candidate) {
        return Some(matches);
    }

    if let Some(files) = parse_multiline_file_list(candidate) {
        return Some(ParsedToolOutput::SearchMatches(files));
    }

    let (exit_code, cleaned_stdout) = clean_command_output(candidate);
    if exit_code.is_some() {
        return Some(ParsedToolOutput::CommandExecution(ParsedCommandExecution {
            exit_code,
            stdout: cleaned_stdout,
            ..Default::default()
        }));
    }

    None
}

fn parse_object_output(map: &Map<String, Value>, depth: usize) -> ParsedToolOutput {
    if let Some(command_execution) = parse_command_execution(map) {
        return ParsedToolOutput::CommandExecution(command_execution);
    }

    if let Some(mcp_result) = parse_mcp_object(map, depth) {
        return ParsedToolOutput::McpResult(mcp_result);
    }

    if let Some(error_output) = parse_error_object(map) {
        return ParsedToolOutput::Error(error_output);
    }

    if let Some(links) = parse_links_from_object(map) {
        return ParsedToolOutput::LinkResults(links);
    }

    if let Some(matches) = parse_search_matches_from_object(map) {
        return ParsedToolOutput::SearchMatches(matches);
    }

    ParsedToolOutput::StructuredData(ParsedStructuredNode::from_value(&Value::Object(
        map.clone(),
    )))
}

fn parse_array_output(items: &[Value], depth: usize) -> ParsedToolOutput {
    if let Some(links) = parse_link_array(items) {
        return ParsedToolOutput::LinkResults(links);
    }

    if let Some(matches) = parse_search_match_array(items) {
        return ParsedToolOutput::SearchMatches(matches);
    }

    if let Some(mcp_result) = parse_mcp_content_blocks(items, depth) {
        return ParsedToolOutput::McpResult(mcp_result);
    }

    if let Some(file_matches) = parse_file_path_array(items) {
        return ParsedToolOutput::SearchMatches(file_matches);
    }

    ParsedToolOutput::StructuredData(ParsedStructuredNode::from_value(&Value::Array(
        items.to_vec(),
    )))
}

fn parse_mcp_object(map: &Map<String, Value>, depth: usize) -> Option<ParsedMcpResult> {
    let is_call_tool_result = map
        .get("content")
        .and_then(Value::as_array)
        .is_some_and(|items| is_mcp_content_block_array(items))
        || map.contains_key("structuredContent")
        || map.contains_key("structured_content")
        || map.contains_key("isError")
        || map.contains_key("is_error");

    if is_call_tool_result {
        let is_error = map
            .get("isError")
            .or_else(|| map.get("is_error"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut parsed = map
            .get("content")
            .and_then(Value::as_array)
            .and_then(|items| parse_mcp_content_blocks(items, depth))
            .unwrap_or_default();
        parsed.is_error |= is_error;
        if parsed.structured_content.is_none() {
            parsed.structured_content = map
                .get("structuredContent")
                .or_else(|| map.get("structured_content"))
                .filter(|value| !value.is_null())
                .map(ParsedStructuredNode::from_value);
        }
        if parsed.error_message.is_none() {
            if let Some(error_value) = map.get("error").filter(|value| !value.is_null()) {
                parsed.error_message = Some(extract_error_message(error_value));
                parsed.is_error = true;
            }
        }
        return Some(parsed);
    }

    let is_codex_mcp_wrapper = (map.contains_key("result") || map.contains_key("error"))
        && map.keys().all(|key| {
            matches!(
                key.as_str(),
                "result" | "error" | "metadata" | "status" | "server" | "tool"
            )
        });

    if !is_codex_mcp_wrapper {
        return None;
    }

    let mut parsed = ParsedMcpResult::default();
    if let Some(error_value) = map.get("error").filter(|value| !value.is_null()) {
        parsed.is_error = true;
        parsed.error_message = Some(extract_error_message(error_value));
    }

    if let Some(result_value) = map.get("result").filter(|value| !value.is_null()) {
        if depth < MAX_RECURSION_DEPTH {
            if let Some(nested_map) = result_value.as_object() {
                if let Some(inner_mcp) = parse_mcp_object(nested_map, depth + 1) {
                    parsed.is_error |= inner_mcp.is_error;
                    if parsed.error_message.is_none() {
                        parsed.error_message = inner_mcp.error_message;
                    }
                    parsed.text_blocks = inner_mcp.text_blocks;
                    parsed.links = inner_mcp.links;
                    parsed.structured_content = inner_mcp.structured_content;
                    parsed.nested_output = inner_mcp.nested_output;
                    return Some(parsed);
                }
            }
            match parse_value_inner(result_value, depth + 1) {
                Some(ParsedToolOutput::PlainText(text)) => parsed.text_blocks.push(text),
                Some(other) => parsed.nested_output = Some(Box::new(other)),
                None => {}
            }
        } else {
            parsed.structured_content = Some(ParsedStructuredNode::from_value(result_value));
        }
    }

    if parsed.error_message.is_none()
        && parsed.text_blocks.is_empty()
        && parsed.nested_output.is_none()
        && parsed.structured_content.is_none()
        && parsed.links.is_empty()
    {
        return None;
    }

    Some(parsed)
}

fn is_mcp_content_block_array(items: &[Value]) -> bool {
    !items.is_empty()
        && items.iter().all(|item| {
            item.as_object()
                .and_then(|object| object.get("type"))
                .and_then(Value::as_str)
                .is_some_and(|block_type| {
                    matches!(
                        block_type,
                        "text" | "image" | "resource" | "resource_link" | "audio"
                    )
                })
        })
}

fn parse_mcp_content_blocks(items: &[Value], depth: usize) -> Option<ParsedMcpResult> {
    if !is_mcp_content_block_array(items) {
        return None;
    }

    let mut result = ParsedMcpResult::default();
    for item in items {
        let Some(object) = item.as_object() else {
            continue;
        };
        let block_type = object.get("type").and_then(Value::as_str).unwrap_or("");
        match block_type {
            "text" => {
                if let Some(text) = object.get("text").and_then(Value::as_str) {
                    if !text.is_empty() {
                        result.text_blocks.push(text.to_string());
                    }
                }
            }
            "resource_link" => {
                if let Some(uri) = object.get("uri").and_then(Value::as_str) {
                    let title = object
                        .get("name")
                        .or_else(|| object.get("title"))
                        .and_then(Value::as_str)
                        .unwrap_or(uri)
                        .to_string();
                    let snippet = object
                        .get("description")
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned);
                    result.links.push(ParsedLinkResult {
                        title,
                        url: uri.to_string(),
                        snippet,
                    });
                }
            }
            "resource" => {
                if let Some(resource) = object.get("resource").and_then(Value::as_object) {
                    if let Some(text) = resource.get("text").and_then(Value::as_str) {
                        if !text.is_empty() {
                            result.text_blocks.push(text.to_string());
                        }
                    }
                    if let Some(uri) = resource.get("uri").and_then(Value::as_str) {
                        result.links.push(ParsedLinkResult {
                            title: uri.to_string(),
                            url: uri.to_string(),
                            snippet: None,
                        });
                    }
                }
            }
            _ => {}
        }
    }

    if result.text_blocks.len() == 1 && depth < MAX_RECURSION_DEPTH {
        if let Some(single_text) = result.text_blocks.first() {
            if let Some(parsed_nested) = parse_json_text_with_depth(single_text, depth + 1) {
                result.text_blocks.clear();
                result.nested_output = Some(Box::new(parsed_nested));
            }
        }
    }

    Some(result)
}

fn parse_json_text_with_depth(text: &str, depth: usize) -> Option<ParsedToolOutput> {
    parse_string_output(text, depth)
}

fn parse_command_execution(map: &Map<String, Value>) -> Option<ParsedCommandExecution> {
    let has_direct_command_field = map.contains_key("stdout")
        || map.contains_key("stderr")
        || map.contains_key("formatted_output")
        || map.contains_key("formattedOutput")
        || map.contains_key("exit_code")
        || map.contains_key("exitCode");

    let has_output_with_exec_hint = map.contains_key("output")
        && (map.contains_key("exit")
            || map.contains_key("exit_code")
            || map.contains_key("exitCode")
            || map.contains_key("command")
            || map.contains_key("CommandLine")
            || map.contains_key("command_line")
            || map.contains_key("cmd")
            || map.contains_key("duration_ms")
            || map.contains_key("durationMs"));

    let metadata_map = map.get("metadata").and_then(Value::as_object);
    let metadata_exit_code = metadata_map.and_then(|metadata| {
        metadata
            .get("exit")
            .or_else(|| metadata.get("exit_code"))
            .or_else(|| metadata.get("exitCode"))
            .and_then(Value::as_i64)
    });

    if !has_direct_command_field && !has_output_with_exec_hint && metadata_exit_code.is_none() {
        return None;
    }

    let command = first_command_field(map, &["command", "CommandLine", "command_line", "cmd"])
        .or_else(|| {
            metadata_map.and_then(|metadata| {
                first_command_field(metadata, &["command", "CommandLine", "command_line", "cmd"])
            })
        });
    let raw_stdout = non_empty_string_field(
        map,
        &["stdout", "formatted_output", "formattedOutput", "output"],
    )
    .or_else(|| {
        metadata_map
            .and_then(|metadata| non_empty_string_field(metadata, &["stdout", "output"]))
    });
    let (prefix_exit_code, stdout) = match raw_stdout {
        Some(raw) => clean_command_output(&raw),
        None => (None, None),
    };
    let stderr = non_empty_string_field(map, &["stderr"])
        .or_else(|| metadata_map.and_then(|metadata| non_empty_string_field(metadata, &["stderr"])))
        .and_then(|raw| normalize_output_lines(&raw));
    let exit_code = map
        .get("exit_code")
        .or_else(|| map.get("exitCode"))
        .or_else(|| map.get("exit"))
        .and_then(Value::as_i64)
        .or(metadata_exit_code)
        .or(prefix_exit_code);
    let duration_ms = map
        .get("duration_ms")
        .or_else(|| map.get("durationMs"))
        .or_else(|| metadata_map.and_then(|metadata| metadata.get("duration_ms")))
        .or_else(|| metadata_map.and_then(|metadata| metadata.get("durationMs")))
        .and_then(Value::as_u64);
    let error = map
        .get("error")
        .filter(|value| !value.is_null())
        .map(extract_error_message);

    Some(ParsedCommandExecution {
        command,
        stdout,
        stderr,
        exit_code,
        duration_ms,
        error,
    })
}

fn normalize_output_lines(raw: &str) -> Option<String> {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let start = lines.iter().position(|line| !line.trim().is_empty())?;
    let end = lines
        .iter()
        .rposition(|line| !line.trim().is_empty())
        .map_or(start, |index| index + 1);
    Some(lines[start..end].join("\n"))
}

fn clean_command_output(raw: &str) -> (Option<i64>, Option<String>) {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut start = 0;
    while start < lines.len() && lines[start].trim().is_empty() {
        start += 1;
    }

    let mut extracted_exit_code = None;
    if let Some(first_line) = lines.get(start) {
        let trimmed = first_line.trim();
        let prefix = "command exited with code ";
        if trimmed
            .get(..prefix.len())
            .is_some_and(|slice| slice.eq_ignore_ascii_case(prefix))
            && let Some(after_prefix) = trimmed.get(prefix.len()..)
        {
            let token = after_prefix
                .split(|character: char| character == '.' || character.is_whitespace())
                .next()
                .unwrap_or("");
            if let Ok(code) = token.parse::<i64>() {
                extracted_exit_code = Some(code);
                start += 1;
                while start < lines.len() && lines[start].trim().is_empty() {
                    start += 1;
                }
            }
        }
    }

    if let Some(header_line) = lines.get(start) {
        let trimmed = header_line.trim();
        if trimmed.eq_ignore_ascii_case("command output:")
            || (extracted_exit_code.is_some() && trimmed.eq_ignore_ascii_case("output:"))
        {
            start += 1;
            while start < lines.len() && lines[start].trim().is_empty() {
                start += 1;
            }
        }
    }

    let mut end = lines.len();
    while end > start && lines[end - 1].trim().is_empty() {
        end -= 1;
    }

    if start >= end {
        (extracted_exit_code, None)
    } else {
        (extracted_exit_code, Some(lines[start..end].join("\n")))
    }
}

fn value_to_command_string(value: &Value) -> Option<String> {
    match value {
        Value::String(command) if !command.trim().is_empty() => Some(command.clone()),
        Value::Array(parts) => {
            let string_parts: Vec<&str> = parts.iter().filter_map(Value::as_str).collect();
            if string_parts.is_empty() {
                None
            } else {
                Some(string_parts.join(" "))
            }
        }
        _ => None,
    }
}

fn parse_error_object(map: &Map<String, Value>) -> Option<ParsedErrorOutput> {
    if let Some(error_value) = map.get("error").filter(|value| !value.is_null()) {
        let code = map
            .get("code")
            .and_then(scalar_to_string)
            .or_else(|| {
                error_value
                    .as_object()
                    .and_then(|error_map| error_map.get("code"))
                    .and_then(scalar_to_string)
            });
        let title = map
            .get("title")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let message = extract_error_message(error_value);
        let details = map
            .get("details")
            .or_else(|| {
                error_value
                    .as_object()
                    .and_then(|error_map| error_map.get("details"))
            })
            .filter(|value| !value.is_null())
            .map(ParsedStructuredNode::from_value);
        return Some(ParsedErrorOutput {
            title,
            code,
            message,
            details,
        });
    }

    let message = non_empty_string_field(map, &["message"])?;
    let status_is_error = map
        .get("status")
        .and_then(Value::as_str)
        .is_some_and(|status| {
            status.eq_ignore_ascii_case("error") || status.eq_ignore_ascii_case("failed")
        });
    let has_error_metadata =
        map.contains_key("code") || map.contains_key("stack") || map.contains_key("details");

    if !status_is_error && !has_error_metadata {
        return None;
    }

    let title = map
        .get("title")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let code = map.get("code").and_then(scalar_to_string);
    let details = map
        .get("details")
        .or_else(|| map.get("stack"))
        .filter(|value| !value.is_null())
        .map(ParsedStructuredNode::from_value);

    Some(ParsedErrorOutput {
        title,
        code,
        message,
        details,
    })
}

fn extract_error_message(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Object(map) => {
            if let Some(message) = non_empty_string_field(map, &["message", "error", "detail"]) {
                if let Some(code) = map.get("code").and_then(scalar_to_string) {
                    return format!("{code}: {message}");
                }
                return message;
            }
            serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
        }
        other => other.to_string(),
    }
}

fn parse_links_from_object(map: &Map<String, Value>) -> Option<Vec<ParsedLinkResult>> {
    for key in ["results", "hits", "items", "links"] {
        if let Some(array) = map.get(key).and_then(Value::as_array) {
            if let Some(links) = parse_link_array(array) {
                return Some(links);
            }
        }
    }
    None
}

fn parse_link_array(items: &[Value]) -> Option<Vec<ParsedLinkResult>> {
    if items.is_empty() {
        return None;
    }

    let mut links = Vec::with_capacity(items.len());
    for item in items {
        let object = item.as_object()?;
        let url = object
            .get("url")
            .or_else(|| object.get("href"))
            .and_then(Value::as_str)?;
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return None;
        }
        let title = object
            .get("title")
            .or_else(|| object.get("name"))
            .and_then(Value::as_str)
            .filter(|text| !text.trim().is_empty())
            .unwrap_or(url)
            .to_string();
        let snippet = non_empty_string_field(object, &["snippet", "description", "summary"]);
        links.push(ParsedLinkResult {
            title,
            url: url.to_string(),
            snippet,
        });
    }

    Some(links)
}

fn parse_search_matches_from_object(map: &Map<String, Value>) -> Option<Vec<ParsedSearchMatch>> {
    for key in ["matches", "results", "files", "paths"] {
        if let Some(array) = map.get(key).and_then(Value::as_array) {
            if let Some(matches) = parse_search_match_array(array) {
                return Some(matches);
            }
            if let Some(files) = parse_file_path_array(array) {
                return Some(files);
            }
        }
    }
    None
}

fn parse_search_match_array(items: &[Value]) -> Option<Vec<ParsedSearchMatch>> {
    if items.is_empty() {
        return None;
    }

    let mut matches = Vec::with_capacity(items.len());
    for item in items {
        let object = item.as_object()?;
        let path = non_empty_string_field(object, &["path", "file", "file_path", "filename"])?;
        if path.starts_with("http://") || path.starts_with("https://") {
            return None;
        }
        let line = object
            .get("line")
            .or_else(|| object.get("line_number"))
            .or_else(|| object.get("lineNumber"))
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok());
        let column = object
            .get("column")
            .or_else(|| object.get("col"))
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok());
        let snippet =
            non_empty_string_field(object, &["text", "content", "snippet", "match", "preview"]);
        matches.push(ParsedSearchMatch {
            path,
            line,
            column,
            snippet,
        });
    }

    Some(matches)
}

fn parse_file_path_array(items: &[Value]) -> Option<Vec<ParsedSearchMatch>> {
    if items.is_empty() {
        return None;
    }

    let mut matches = Vec::with_capacity(items.len());
    for item in items {
        let path = item.as_str()?.trim();
        if !looks_like_file_path(path) {
            return None;
        }
        matches.push(ParsedSearchMatch {
            path: path.to_string(),
            line: None,
            column: None,
            snippet: None,
        });
    }

    Some(matches)
}

fn looks_like_file_path(candidate: &str) -> bool {
    if candidate.is_empty()
        || candidate.contains('\n')
        || candidate.contains('\r')
        || candidate.starts_with("http://")
        || candidate.starts_with("https://")
        || candidate.starts_with('!')
        || candidate.contains(['*', '?'])
    {
        return false;
    }
    if candidate.contains('/') || candidate.contains('\\') {
        return true;
    }
    if let Some((_, extension)) = candidate.rsplit_once('.') {
        return !extension.is_empty()
            && extension.len() <= 10
            && extension
                .chars()
                .all(|character| character.is_ascii_alphanumeric())
            // Rejects version numbers and decimals such as `1.0` or `3.14`.
            && extension
                .chars()
                .any(|character| character.is_ascii_alphabetic());
    }
    false
}

fn parse_multiline_grep_output(text: &str) -> Option<ParsedToolOutput> {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.trim().is_empty())
        .collect();
    if lines.len() < MIN_GREP_LINES {
        return None;
    }

    let mut matches = Vec::new();
    for line in &lines {
        if let Some(parsed_match) = parse_grep_line(line) {
            matches.push(parsed_match);
        }
    }

    // Require at least 60% of non-empty lines to match so normal prose with colons is ignored.
    if matches.len() >= MIN_GREP_LINES && matches.len() * 5 >= lines.len() * 3 {
        Some(ParsedToolOutput::SearchMatches(matches))
    } else {
        None
    }
}

fn parse_grep_line(line: &str) -> Option<ParsedSearchMatch> {
    let trimmed = line.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return None;
    }

    let drive_prefix_len = windows_drive_prefix_len(trimmed);
    let (path_after_drive, remainder) = trimmed.get(drive_prefix_len..)?.split_once(':')?;
    let path = trimmed.get(..drive_prefix_len + path_after_drive.len())?;
    if !looks_like_file_path(path) {
        return None;
    }

    let (line_number_str, snippet_after_line) = remainder.split_once(':')?;
    let line_number = line_number_str.parse::<u32>().ok()?;
    if line_number == 0 {
        return None;
    }

    let (column, snippet) = if let Some((col_str, after_col)) = snippet_after_line.split_once(':') {
        if let Ok(parsed_column) = col_str.parse::<u32>() {
            (Some(parsed_column), after_col.trim_start())
        } else {
            (None, snippet_after_line.trim_start())
        }
    } else {
        (None, snippet_after_line.trim_start())
    };

    Some(ParsedSearchMatch {
        path: path.to_string(),
        line: Some(line_number),
        column,
        snippet: (!snippet.is_empty()).then(|| snippet.to_string()),
    })
}

/// Length of a leading `C:\` or `C:/` drive prefix, so the drive colon is not taken as the
/// `path:line` separator in grep output.
fn windows_drive_prefix_len(text: &str) -> usize {
    let bytes = text.as_bytes();
    match bytes {
        [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic() => 3,
        _ => 0,
    }
}

fn parse_unified_diff(text: &str) -> Option<ParsedUnifiedDiff> {
    let mut files: Vec<ParsedDiffFile> = Vec::new();
    let mut current_file: Option<ParsedDiffFile> = None;
    let mut saw_hunk_header = false;
    let mut saw_diff_header = false;
    let mut saw_change_line = false;
    let mut current_file_saw_hunk = false;

    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');

        if line.starts_with("diff --git ") {
            if let Some(finished) = current_file.take() {
                if !finished.lines.is_empty() {
                    files.push(finished);
                }
            }
            saw_diff_header = true;
            current_file_saw_hunk = false;
            let header = line
                .split_whitespace()
                .last()
                .and_then(|segment| segment.strip_prefix("b/"))
                .map(ToOwned::to_owned);
            current_file = Some(ParsedDiffFile {
                header,
                ..Default::default()
            });
            push_diff_line(
                current_file.as_mut(),
                ParsedDiffLineKind::FileHeader,
                line.to_string(),
            );
            continue;
        }

        if line.starts_with("--- ") {
            if current_file_saw_hunk {
                if let Some(finished) = current_file.take() {
                    if !finished.lines.is_empty() {
                        files.push(finished);
                    }
                }
                current_file_saw_hunk = false;
            }
            saw_diff_header = true;
            let file = current_file.get_or_insert_with(ParsedDiffFile::default);
            push_diff_line(Some(file), ParsedDiffLineKind::FileHeader, line.to_string());
            continue;
        }

        if line.starts_with("+++ ") {
            saw_diff_header = true;
            let file = current_file.get_or_insert_with(ParsedDiffFile::default);
            if file.header.is_none() {
                let candidate = line.trim_start_matches("+++ ").trim();
                let cleaned = candidate
                    .strip_prefix("b/")
                    .or_else(|| candidate.strip_prefix("a/"))
                    .unwrap_or(candidate);
                if !cleaned.is_empty() && cleaned != "/dev/null" {
                    file.header = Some(cleaned.to_string());
                }
            }
            push_diff_line(Some(file), ParsedDiffLineKind::FileHeader, line.to_string());
            continue;
        }

        if line.starts_with("index ") && current_file.is_some() && !current_file_saw_hunk {
            push_diff_line(
                current_file.as_mut(),
                ParsedDiffLineKind::FileHeader,
                line.to_string(),
            );
            continue;
        }

        if line.starts_with("@@ ") && line.contains(" @@") {
            saw_hunk_header = true;
            current_file_saw_hunk = true;
            let file = current_file.get_or_insert_with(ParsedDiffFile::default);
            push_diff_line(Some(file), ParsedDiffLineKind::HunkHeader, line.to_string());
            continue;
        }

        if let Some(file) = current_file.as_mut() {
            if line.starts_with('+') && !line.starts_with("+++") {
                saw_change_line = true;
                file.additions += 1;
                push_diff_line(Some(file), ParsedDiffLineKind::Addition, line.to_string());
            } else if line.starts_with('-') && !line.starts_with("---") {
                saw_change_line = true;
                file.deletions += 1;
                push_diff_line(Some(file), ParsedDiffLineKind::Deletion, line.to_string());
            } else {
                push_diff_line(Some(file), ParsedDiffLineKind::Context, line.to_string());
            }
        }
    }

    if let Some(finished) = current_file.take() {
        if !finished.lines.is_empty() {
            files.push(finished);
        }
    }

    if saw_hunk_header && (saw_diff_header || saw_change_line) && !files.is_empty() {
        Some(ParsedUnifiedDiff { files })
    } else {
        None
    }
}

fn push_diff_line(file: Option<&mut ParsedDiffFile>, kind: ParsedDiffLineKind, text: String) {
    let Some(file) = file else {
        return;
    };
    if file.lines.len() < MAX_DIFF_LINES_PER_FILE {
        file.lines.push(ParsedDiffLine { kind, text });
    } else {
        file.truncated_count += 1;
    }
}

fn parse_multiline_file_list(text: &str) -> Option<Vec<ParsedSearchMatch>> {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if lines.len() < MIN_GREP_LINES {
        return None;
    }

    let mut matches = Vec::with_capacity(lines.len().min(MAX_FILE_LIST_ITEMS));
    for line in &lines {
        if line.contains('\t')
            || line.contains("://")
            || line.starts_with("- ")
            || line.starts_with("* ")
            || line.starts_with('#')
            || line.starts_with('>')
            || line.ends_with('.')
            || line.ends_with(',')
            || line.ends_with(':')
            || line.ends_with(';')
            || line.matches(' ').count() > 1
        {
            return None;
        }
        if !looks_like_file_path(line) {
            return None;
        }
        if matches.len() < MAX_FILE_LIST_ITEMS {
            matches.push(ParsedSearchMatch {
                path: (*line).to_string(),
                line: None,
                column: None,
                snippet: None,
            });
        }
    }

    Some(matches)
}

fn non_empty_string_field(map: &Map<String, Value>, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(text) = map.get(*key).and_then(Value::as_str) {
            if !text.is_empty() {
                return Some(text.to_string());
            }
        }
    }
    None
}

fn scalar_to_string(value: &Value) -> Option<String> {
    match value {
        Value::String(text) if !text.is_empty() => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_parse_command_execution_output() {
        let parsed = parse_raw_output(&json!({
            "command": "cargo test",
            "stdout": "running 2 tests\nok",
            "stderr": "warning: unused variable",
            "exit_code": 0,
            "duration_ms": 128
        }))
        .expect("should parse command output");

        assert_eq!(
            parsed,
            ParsedToolOutput::CommandExecution(ParsedCommandExecution {
                command: Some("cargo test".to_string()),
                stdout: Some("running 2 tests\nok".to_string()),
                stderr: Some("warning: unused variable".to_string()),
                exit_code: Some(0),
                duration_ms: Some(128),
                error: None,
            })
        );
    }

    #[test]
    fn test_parse_opencode_metadata_command_output() {
        let parsed = parse_raw_output(&json!({
            "metadata": {
                "exit": 1,
                "output": "test failed"
            },
            "error": "Process exited with status 1"
        }))
        .expect("should parse OpenCode metadata");

        match parsed {
            ParsedToolOutput::CommandExecution(command) => {
                assert_eq!(command.exit_code, Some(1));
                assert_eq!(command.stdout.as_deref(), Some("test failed"));
                assert_eq!(
                    command.error.as_deref(),
                    Some("Process exited with status 1")
                );
            }
            other => panic!("expected CommandExecution, got {other:?}"),
        }
    }

    #[test]
    fn test_parse_codex_mcp_result_and_nested_json() {
        let parsed = parse_raw_output(&json!({
            "result": {
                "content": [
                    {
                        "type": "text",
                        "text": "{\"stdout\":\"hello\",\"exit_code\":0}"
                    }
                ],
                "isError": false
            },
            "error": null
        }))
        .expect("should parse Codex MCP result");

        match parsed {
            ParsedToolOutput::McpResult(mcp) => {
                assert!(!mcp.is_error);
                assert!(mcp.text_blocks.is_empty());
                assert!(matches!(
                    mcp.nested_output.as_deref(),
                    Some(ParsedToolOutput::CommandExecution(_))
                ));
            }
            other => panic!("expected McpResult, got {other:?}"),
        }
    }

    #[test]
    fn test_parse_codex_mcp_error() {
        let parsed = parse_raw_output(&json!({
            "result": null,
            "error": {
                "code": -32000,
                "message": "Permission denied"
            }
        }))
        .expect("should parse Codex MCP error");

        match parsed {
            ParsedToolOutput::McpResult(mcp) => {
                assert!(mcp.is_error);
                assert_eq!(
                    mcp.error_message.as_deref(),
                    Some("-32000: Permission denied")
                );
            }
            other => panic!("expected McpResult, got {other:?}"),
        }
    }

    #[test]
    fn test_parse_search_matches_and_file_list() {
        let match_output = parse_raw_output(&json!({
            "matches": [
                {"path": "src/main.rs", "line": 12, "column": 4, "text": "fn main() {}"}
            ]
        }))
        .expect("should parse search matches");

        assert_eq!(
            match_output,
            ParsedToolOutput::SearchMatches(vec![ParsedSearchMatch {
                path: "src/main.rs".to_string(),
                line: Some(12),
                column: Some(4),
                snippet: Some("fn main() {}".to_string()),
            }])
        );

        let file_array = parse_raw_output(&json!(["Cargo.toml", "src/lib.rs"]))
            .expect("should parse file array");
        assert!(matches!(file_array, ParsedToolOutput::SearchMatches(_)));
    }

    #[test]
    fn test_parse_web_links() {
        let parsed = parse_raw_output(&json!({
            "results": [
                {
                    "title": "ACP Schema",
                    "url": "https://agentclientprotocol.com/protocol/v1/schema",
                    "snippet": "Official protocol schema"
                }
            ]
        }))
        .expect("should parse links");

        assert_eq!(
            parsed,
            ParsedToolOutput::LinkResults(vec![ParsedLinkResult {
                title: "ACP Schema".to_string(),
                url: "https://agentclientprotocol.com/protocol/v1/schema".to_string(),
                snippet: Some("Official protocol schema".to_string()),
            }])
        );
    }

    #[test]
    fn test_parse_error_object() {
        let parsed = parse_raw_output(&json!({
            "status": "failed",
            "code": "ENOENT",
            "message": "file not found",
            "details": {"path": "/tmp/missing.txt"}
        }))
        .expect("should parse error object");

        match parsed {
            ParsedToolOutput::Error(error) => {
                assert_eq!(error.code.as_deref(), Some("ENOENT"));
                assert_eq!(error.message, "file not found");
                assert!(error.details.is_some());
            }
            other => panic!("expected Error, got {other:?}"),
        }
    }

    #[test]
    fn test_parse_fenced_json_and_generic_fallback() {
        let fenced = "```json\n{\"status\": \"completed\", \"tokenCount\": 42}\n```";
        let parsed = parse_json_text(fenced).expect("should parse fenced JSON");
        match parsed {
            ParsedToolOutput::StructuredData(ParsedStructuredNode::Object { entries, .. }) => {
                assert_eq!(entries.len(), 2);
            }
            other => panic!("expected StructuredData, got {other:?}"),
        }

        assert_eq!(format_property_key("exit_code"), "Exit Code");
        assert_eq!(format_property_key("tokenCount"), "Token Count");
        assert_eq!(format_property_key("file-path"), "File Path");
    }

    #[test]
    fn test_parse_multiline_grep_ignores_urls() {
        let grep = "src/main.rs:10:fn main()\nsrc/lib.rs:22:pub mod api;";
        assert!(matches!(
            parse_json_text(grep),
            Some(ParsedToolOutput::SearchMatches(_))
        ));

        let urls = "https://example.com:8080/a\nhttps://example.com:8080/b";
        assert!(parse_json_text(urls).is_none());
    }

    #[test]
    fn test_parse_depth_limit_and_null() {
        assert!(parse_raw_output(&Value::Null).is_none());
        let deeply_nested = json!({
            "result": "{\"result\":\"{\\\"result\\\":{\\\"a\\\":1}}\"}"
        });
        assert!(parse_raw_output(&deeply_nested).is_some());
    }

    #[test]
    fn test_parse_unified_diff_single_and_multi_file() {
        let single_diff = "diff --git a/src/lib.rs b/src/lib.rs\nindex 111..222 100644\n--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1,2 +1,2 @@\n-old\n+new\n ctx";
        match parse_json_text(single_diff) {
            Some(ParsedToolOutput::UnifiedDiff(diff)) => {
                assert_eq!(diff.files.len(), 1);
                assert_eq!(diff.files[0].header.as_deref(), Some("src/lib.rs"));
                assert_eq!(diff.files[0].additions, 1);
                assert_eq!(diff.files[0].deletions, 1);
            }
            other => panic!("expected UnifiedDiff, got {other:?}"),
        }

        let multi_diff = "--- a/a.rs\n+++ b/a.rs\n@@ -1 +1 @@\n-1\n+2\n--- a/b.rs\n+++ b/b.rs\n@@ -1 +1 @@\n-3\n+4\n";
        match parse_json_text(multi_diff) {
            Some(ParsedToolOutput::UnifiedDiff(diff)) => {
                assert_eq!(diff.files.len(), 2);
                assert_eq!(diff.files[0].header.as_deref(), Some("a.rs"));
                assert_eq!(diff.files[1].header.as_deref(), Some("b.rs"));
            }
            other => panic!("expected multi-file UnifiedDiff, got {other:?}"),
        }
    }

    #[test]
    fn test_parse_multiline_file_list_and_rejects_prose_and_cat_numbered() {
        let file_list = "src/main.rs\nsrc/lib.rs\nCargo.toml";
        match parse_json_text(file_list) {
            Some(ParsedToolOutput::SearchMatches(matches)) => {
                assert_eq!(matches.len(), 3);
                assert_eq!(matches[0].path, "src/main.rs");
                assert!(matches[0].line.is_none());
            }
            other => panic!("expected SearchMatches file list, got {other:?}"),
        }

        let cat_numbered = "1\tuse std::io;\n2\tfn main() {}";
        assert!(parse_json_text(cat_numbered).is_none());

        let prose = "This is a normal sentence.\nWith another sentence ending nicely.";
        assert!(parse_json_text(prose).is_none());
    }

    #[test]
    fn test_parse_double_encoded_json_string() {
        let double_encoded = "\"{\\\"stdout\\\":\\\"hello\\\",\\\"exit_code\\\":0}\"";
        match parse_json_text(double_encoded) {
            Some(ParsedToolOutput::CommandExecution(command)) => {
                assert_eq!(command.stdout.as_deref(), Some("hello"));
                assert_eq!(command.exit_code, Some(0));
            }
            other => panic!("expected CommandExecution from double-encoded JSON, got {other:?}"),
        }
    }

    #[test]
    fn test_clean_antigravity_command_output_and_crlf() {
        let payload = json!({
            "output": "Command exited with code 0.\n\nCommand output:\n\r\n\r\n    Directory: C:\\Users\r\n\r\nMode   Name\r\n----   ----\r\nd----  FL CLOUD Sounds\r\n",
            "exit_code": 0
        });
        match parse_raw_output(&payload) {
            Some(ParsedToolOutput::CommandExecution(command)) => {
                assert_eq!(command.exit_code, Some(0));
                assert_eq!(
                    command.stdout.as_deref(),
                    Some("    Directory: C:\\Users\n\nMode   Name\n----   ----\nd----  FL CLOUD Sounds")
                );
            }
            other => panic!("expected CommandExecution, got {other:?}"),
        }
        assert_eq!(extract_exit_code(&payload), Some(0));

        let plain = "Command exited with code 1.\n\nCommand output:\npermission denied\r\n";
        match parse_json_text(plain) {
            Some(ParsedToolOutput::CommandExecution(command)) => {
                assert_eq!(command.exit_code, Some(1));
                assert_eq!(command.stdout.as_deref(), Some("permission denied"));
            }
            other => panic!("expected CommandExecution from plain wrapper, got {other:?}"),
        }

        let empty = "Command exited with code 0.\n\nCommand output:\n\r\n\r\n";
        match parse_json_text(empty) {
            Some(ParsedToolOutput::CommandExecution(command)) => {
                assert_eq!(command.exit_code, Some(0));
                assert_eq!(command.stdout, None);
            }
            other => panic!("expected empty CommandExecution, got {other:?}"),
        }
    }

    #[test]
    fn test_extract_tool_input_metadata_and_unwrap_code_fence() {
        let input = json!({
            "CommandLine": "Get-ChildItem -Force",
            "WaitMsBeforeAsync": 5000,
            "toolSummary": "List directory contents",
            "toolAction": "Listing directory contents",
            "Cwd": "C:\\Users\\User"
        });
        let meta = extract_tool_input_metadata(&input);
        assert_eq!(meta.summary.as_deref(), Some("List directory contents"));
        assert_eq!(
            meta.action_in_progress.as_deref(),
            Some("Listing directory contents")
        );
        assert_eq!(
            meta.explicit_summary.as_deref(),
            Some("List directory contents")
        );
        assert_eq!(
            meta.explicit_action.as_deref(),
            Some("Listing directory contents")
        );
        assert_eq!(meta.command.as_deref(), Some("Get-ChildItem -Force"));
        assert_eq!(meta.working_dir.as_deref(), Some("C:\\Users\\User"));

        let long_desc = "a".repeat(141);
        let ignored_multiline = json!({ "description": "line one\nline two" });
        let ignored_long = json!({ "description": long_desc });
        assert_eq!(extract_tool_input_metadata(&ignored_multiline).summary, None);
        assert_eq!(extract_tool_input_metadata(&ignored_long).summary, None);

        assert_eq!(
            unwrap_code_fence("```json\n{\"a\": 1}\n```"),
            "{\"a\": 1}"
        );
        assert_eq!(unwrap_code_fence("plain command"), "plain command");
    }

    #[test]
    fn test_unwrap_code_fence_with_backticks_inside_json_string() {
        let fenced = "```json\n{\n  \"text\": \"```rust\\nfn main() {}\\n```\"\n}\n```";
        assert_eq!(
            unwrap_code_fence(fenced),
            "{\n  \"text\": \"```rust\\nfn main() {}\\n```\"\n}"
        );

        let two_blocks = "```\nfirst\n```\n```\nsecond\n```";
        assert_eq!(unwrap_code_fence(two_blocks), two_blocks);
    }

    #[test]
    fn test_parse_grep_output_with_windows_absolute_paths() {
        let parsed = parse_json_text(
            "C:\\proj\\src\\main.rs:12:fn main() {}\nD:/proj/src/lib.rs:3:5:pub mod parser;",
        )
        .expect("should parse grep output");

        assert_eq!(
            parsed,
            ParsedToolOutput::SearchMatches(vec![
                ParsedSearchMatch {
                    path: "C:\\proj\\src\\main.rs".to_string(),
                    line: Some(12),
                    column: None,
                    snippet: Some("fn main() {}".to_string()),
                },
                ParsedSearchMatch {
                    path: "D:/proj/src/lib.rs".to_string(),
                    line: Some(3),
                    column: Some(5),
                    snippet: Some("pub mod parser;".to_string()),
                },
            ])
        );
    }

    #[test]
    fn test_file_list_heuristic_rejects_globs_and_version_numbers() {
        assert_eq!(parse_json_text("*.log\nbuild.txt"), None);
        assert_eq!(parse_json_text("1.0\n3.14"), None);
        assert!(matches!(
            parse_json_text("Cargo.toml\napp/[id]/page.tsx"),
            Some(ParsedToolOutput::SearchMatches(_))
        ));
    }
}
