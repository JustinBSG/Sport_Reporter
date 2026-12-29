//! Discord embed field chunking and pagination matching `src/core/embedChunker.ts`.

use crate::embed::{EmbedBuilder, EmbedField};

pub const DISCORD_FIELD_VALUE_MAX: usize = 1024;
pub const DISCORD_EMBED_SAFE_TOTAL_CHARS: usize = 5600;
pub const DISCORD_EMBED_SAFE_MAX_FIELDS: usize = 20;

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

fn slice_utf16(s: &str, max_units: usize) -> &str {
    let mut units = 0usize;
    let mut end = 0usize;
    for (idx, ch) in s.char_indices() {
        let ch_units = ch.len_utf16();
        if units + ch_units > max_units {
            return &s[..idx];
        }
        units += ch_units;
        end = idx + ch.len_utf8();
    }
    &s[..end]
}

pub fn chunk_field_lines<S: AsRef<str>>(lines: &[S], max_field_len: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current: Vec<String> = Vec::new();
    let mut current_len = 0usize;

    for raw_line in lines {
        let raw = raw_line.as_ref();
        let line = if utf16_len(raw) > max_field_len {
            let keep = max_field_len.saturating_sub(3);
            format!("{}...", slice_utf16(raw, keep))
        } else {
            raw.to_owned()
        };
        let line_len = utf16_len(&line);
        let addition = usize::from(!current.is_empty()) + line_len;

        if !current.is_empty() && current_len + addition > max_field_len {
            chunks.push(current.join("\n"));
            current_len = line_len;
            current = vec![line];
        } else {
            current.push(line);
            current_len += addition;
        }
    }

    if !current.is_empty() {
        chunks.push(current.join("\n"));
    }

    chunks
}

pub fn fit_lines_within_single_field<S: AsRef<str>>(lines: &[S], max_field_len: usize) -> String {
    let mut kept: Vec<&str> = Vec::new();
    let mut len = 0usize;

    for raw_line in lines {
        let line = raw_line.as_ref();
        let addition = usize::from(!kept.is_empty()) + utf16_len(line);
        if len + addition > max_field_len {
            break;
        }
        kept.push(line);
        len += addition;
    }

    if kept.is_empty() {
        if let Some(first) = lines.first() {
            return slice_utf16(first.as_ref(), max_field_len).to_owned();
        }
    }

    kept.join("\n")
}

fn measure_base_embed(embed: &EmbedBuilder) -> (usize, usize) {
    let e = embed.as_embed();
    let chars = e.title.as_deref().map_or(0, utf16_len)
        + e.description.as_deref().map_or(0, utf16_len)
        + e.author.as_ref().map_or(0, |a| utf16_len(&a.name))
        + e.footer.as_ref().map_or(0, |f| utf16_len(&f.text));
    (chars, e.fields.len())
}

pub fn paginate_embed_fields<F>(create_base_embed: F, fields: &[EmbedField]) -> Vec<EmbedBuilder>
where
    F: Fn(usize) -> EmbedBuilder,
{
    if fields.is_empty() {
        return vec![create_base_embed(0)];
    }

    let mut embeds = Vec::new();
    let mut page_index = 0usize;
    let mut current_embed = create_base_embed(page_index);
    let (mut current_chars, mut current_field_count) = measure_base_embed(&current_embed);

    for field in fields {
        let field_chars = utf16_len(&field.name) + utf16_len(&field.value);
        let exceeds_limits = current_field_count > 0
            && (current_field_count >= DISCORD_EMBED_SAFE_MAX_FIELDS
                || current_chars + field_chars > DISCORD_EMBED_SAFE_TOTAL_CHARS);

        if exceeds_limits {
            embeds.push(current_embed);
            page_index += 1;
            current_embed = create_base_embed(page_index);
            (current_chars, current_field_count) = measure_base_embed(&current_embed);
        }

        current_embed.add_field(field.clone());
        current_chars += field_chars;
        current_field_count += 1;
    }

    embeds.push(current_embed);
    embeds
}
