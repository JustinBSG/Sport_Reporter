//! Conversions between provider-agnostic `sr_core::embed` models and `twilight_model` types.

use chrono::DateTime;
use sr_core::embed::{ActionRow, Attachment, Button, ButtonStyle, Embed, EmbedField};
use twilight_model::application::command::{
    Command, CommandOption, CommandOptionChoice, CommandOptionChoiceValue, CommandOptionType,
    CommandOptionValue, CommandType,
};
use twilight_model::channel::message::component::{
    ActionRow as TwilightActionRow, Button as TwilightButton, ButtonStyle as TwilightButtonStyle,
    Component as TwilightComponent,
};
use twilight_model::channel::message::embed::{
    Embed as TwilightEmbed, EmbedAuthor as TwilightEmbedAuthor, EmbedField as TwilightEmbedField,
    EmbedFooter as TwilightEmbedFooter, EmbedImage as TwilightEmbedImage,
    EmbedThumbnail as TwilightEmbedThumbnail,
};
use twilight_model::channel::message::EmojiReactionType;
use twilight_model::channel::ChannelType;
use twilight_model::http::attachment::Attachment as TwilightAttachment;
use twilight_model::id::Id;
use twilight_model::util::Timestamp;

/// Converts an `sr_core::embed::Embed` to a `twilight_model::channel::message::Embed`.
pub fn to_twilight_embed(embed: &Embed) -> TwilightEmbed {
    TwilightEmbed {
        author: embed.author.as_ref().map(|a| TwilightEmbedAuthor {
            icon_url: a.icon_url.clone(),
            name: a.name.clone(),
            proxy_icon_url: None,
            url: a.url.clone(),
        }),
        color: embed.color,
        description: embed.description.clone(),
        fields: embed.fields.iter().map(to_twilight_embed_field).collect(),
        flags: None,
        footer: embed.footer.as_ref().map(|f| TwilightEmbedFooter {
            icon_url: f.icon_url.clone(),
            proxy_icon_url: None,
            text: f.text.clone(),
        }),
        image: embed.image.as_ref().map(|img| TwilightEmbedImage {
            content_type: None,
            flags: None,
            height: None,
            placeholder: None,
            placeholder_version: None,
            proxy_url: None,
            url: img.url.clone(),
            width: None,
        }),
        kind: "rich".to_owned(),
        provider: None,
        thumbnail: embed
            .thumbnail
            .as_ref()
            .map(|thumb| TwilightEmbedThumbnail {
                height: None,
                proxy_url: None,
                url: thumb.url.clone(),
                width: None,
            }),
        timestamp: embed.timestamp.as_deref().and_then(|raw| {
            DateTime::parse_from_rfc3339(raw)
                .ok()
                .and_then(|dt| Timestamp::from_micros(dt.timestamp_micros()).ok())
        }),
        title: embed.title.clone(),
        url: embed.url.clone(),
        video: None,
    }
}

/// Converts a slice of `sr_core::embed::Embed` into `twilight_model` embeds.
pub fn to_twilight_embeds(embeds: &[Embed]) -> Vec<TwilightEmbed> {
    embeds.iter().map(to_twilight_embed).collect()
}

/// Converts an `sr_core::embed::EmbedField` to a `twilight_model` embed field.
pub fn to_twilight_embed_field(field: &EmbedField) -> TwilightEmbedField {
    TwilightEmbedField {
        inline: field.inline,
        name: field.name.clone(),
        value: field.value.clone(),
    }
}

/// Converts an `sr_core::embed::ButtonStyle` to a `twilight_model` button style.
pub const fn to_twilight_button_style(style: ButtonStyle) -> TwilightButtonStyle {
    match style {
        ButtonStyle::Primary => TwilightButtonStyle::Primary,
        ButtonStyle::Secondary => TwilightButtonStyle::Secondary,
        ButtonStyle::Success => TwilightButtonStyle::Success,
        ButtonStyle::Danger => TwilightButtonStyle::Danger,
        ButtonStyle::Link => TwilightButtonStyle::Link,
    }
}

/// Converts an `sr_core::embed::Button` to a `twilight_model` button component.
pub fn to_twilight_button(button: &Button) -> TwilightButton {
    TwilightButton {
        custom_id: button.custom_id.clone(),
        disabled: button.disabled,
        emoji: button
            .emoji
            .as_ref()
            .map(|unicode| EmojiReactionType::Unicode {
                name: unicode.clone(),
            }),
        id: None,
        label: button.label.clone(),
        sku_id: None,
        style: to_twilight_button_style(button.style),
        url: button.url.clone(),
    }
}

/// Converts an `sr_core::embed::ActionRow` to a `twilight_model` `Component::ActionRow`.
pub fn to_twilight_action_row(row: &ActionRow) -> TwilightComponent {
    TwilightComponent::ActionRow(TwilightActionRow {
        components: row
            .components
            .iter()
            .map(|btn| TwilightComponent::Button(to_twilight_button(btn)))
            .collect(),
        id: None,
    })
}

/// Converts a slice of `sr_core::embed::ActionRow` into `twilight_model` components.
pub fn to_twilight_components(rows: &[ActionRow]) -> Vec<TwilightComponent> {
    rows.iter().map(to_twilight_action_row).collect()
}

/// Converts a slice of `sr_core::embed::Attachment` into `twilight_model` HTTP attachments.
pub fn to_twilight_attachments(attachments: &[Attachment]) -> Vec<TwilightAttachment> {
    attachments
        .iter()
        .enumerate()
        .map(|(idx, att)| {
            let mut tw = TwilightAttachment::from_bytes(
                att.filename.clone(),
                att.data.clone(),
                (idx as u64) + 1,
            );
            tw.description.clone_from(&att.description);
            tw
        })
        .collect()
}

/// Builds a top-level chat-input slash command definition.
pub fn slash_command(name: &str, description: &str, options: Vec<CommandOption>) -> Command {
    Command {
        application_id: None,
        contexts: None,
        default_member_permissions: None,
        description: description.to_owned(),
        description_localizations: None,
        #[allow(deprecated)]
        dm_permission: None,
        guild_id: None,
        id: None,
        integration_types: None,
        kind: CommandType::ChatInput,
        name: name.to_owned(),
        name_localizations: None,
        nsfw: None,
        options,
        version: Id::new(1),
    }
}

/// Builds a subcommand option for a slash command.
pub fn subcommand_opt(name: &str, description: &str, options: Vec<CommandOption>) -> CommandOption {
    CommandOption {
        autocomplete: None,
        channel_types: None,
        choices: None,
        description: description.to_owned(),
        description_localizations: None,
        file_types: None,
        kind: CommandOptionType::SubCommand,
        max_length: None,
        max_value: None,
        min_length: None,
        min_value: None,
        name: name.to_owned(),
        name_localizations: None,
        options: Some(options),
        required: None,
    }
}

/// Builds a string choice pair.
pub fn string_choice(name: &str, value: &str) -> CommandOptionChoice {
    CommandOptionChoice {
        name: name.to_owned(),
        name_localizations: None,
        value: CommandOptionChoiceValue::String(value.to_owned()),
    }
}

/// Builds a string option with optional choices or autocomplete.
pub fn string_opt(
    name: &str,
    description: &str,
    required: bool,
    autocomplete: bool,
    choices: Option<Vec<CommandOptionChoice>>,
) -> CommandOption {
    CommandOption {
        autocomplete: autocomplete.then_some(true),
        channel_types: None,
        choices,
        description: description.to_owned(),
        description_localizations: None,
        file_types: None,
        kind: CommandOptionType::String,
        max_length: None,
        max_value: None,
        min_length: None,
        min_value: None,
        name: name.to_owned(),
        name_localizations: None,
        options: None,
        required: Some(required),
    }
}

/// Builds a guild text channel option.
pub fn guild_text_channel_opt(name: &str, description: &str, required: bool) -> CommandOption {
    CommandOption {
        autocomplete: None,
        channel_types: Some(vec![ChannelType::GuildText]),
        choices: None,
        description: description.to_owned(),
        description_localizations: None,
        file_types: None,
        kind: CommandOptionType::Channel,
        max_length: None,
        max_value: None,
        min_length: None,
        min_value: None,
        name: name.to_owned(),
        name_localizations: None,
        options: None,
        required: Some(required),
    }
}

/// Builds an attachment option.
pub fn attachment_opt(name: &str, description: &str, required: bool) -> CommandOption {
    CommandOption {
        autocomplete: None,
        channel_types: None,
        choices: None,
        description: description.to_owned(),
        description_localizations: None,
        file_types: None,
        kind: CommandOptionType::Attachment,
        max_length: None,
        max_value: None,
        min_length: None,
        min_value: None,
        name: name.to_owned(),
        name_localizations: None,
        options: None,
        required: Some(required),
    }
}

/// Builds a bounded integer option.
pub fn integer_opt(
    name: &str,
    description: &str,
    required: bool,
    min_value: i64,
    max_value: i64,
) -> CommandOption {
    CommandOption {
        autocomplete: None,
        channel_types: None,
        choices: None,
        description: description.to_owned(),
        description_localizations: None,
        file_types: None,
        kind: CommandOptionType::Integer,
        max_length: None,
        max_value: Some(CommandOptionValue::Integer(max_value)),
        min_length: None,
        min_value: Some(CommandOptionValue::Integer(min_value)),
        name: name.to_owned(),
        name_localizations: None,
        options: None,
        required: Some(required),
    }
}
