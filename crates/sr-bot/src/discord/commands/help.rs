//! `/help` slash command handler matching `src/discord/commands/help.ts`.

use sr_core::domain::BoxError;
use sr_core::embed::{Embed, EmbedBuilder, EmbedField, NEUTRAL_EMBED_COLOR};
use twilight_model::application::command::{Command, CommandOption, CommandOptionType};

use crate::discord::commands::{CommandReply, SlashInteraction};
use crate::discord::convert::slash_command;

pub fn help_command_data() -> Command {
    slash_command(
        "help",
        "Show all available Sport Reporter slash commands",
        vec![],
    )
}

fn format_basic_options(options: Option<&[CommandOption]>) -> String {
    let Some(opts) = options else {
        return String::new();
    };
    let mut out = String::new();
    for opt in opts {
        if opt.required.unwrap_or(false) {
            out.push_str(&format!(" <{}>", opt.name));
        } else {
            out.push_str(&format!(" [{}]", opt.name));
        }
    }
    out
}

pub fn build_help_embed(commands: &[Command]) -> Embed {
    let mut fields: Vec<EmbedField> = Vec::new();
    let mut general_lines: Vec<String> = Vec::new();

    for cmd in commands {
        let mut sub_lines = Vec::new();
        for opt in &cmd.options {
            match opt.kind {
                CommandOptionType::SubCommand => {
                    let arg_suffix = format_basic_options(opt.options.as_deref());
                    sub_lines.push(format!(
                        "• `/{} {}{arg_suffix}` — {}",
                        cmd.name, opt.name, opt.description
                    ));
                }
                CommandOptionType::SubCommandGroup => {
                    if let Some(nested_opts) = &opt.options {
                        for nested in nested_opts {
                            let arg_suffix = format_basic_options(nested.options.as_deref());
                            sub_lines.push(format!(
                                "• `/{} {} {}{arg_suffix}` — {}",
                                cmd.name, opt.name, nested.name, nested.description
                            ));
                        }
                    }
                }
                _ => {}
            }
        }

        if !sub_lines.is_empty() {
            let value: String = sub_lines.join("\n").chars().take(1024).collect();
            fields.push(EmbedField::new(format!("/{}", cmd.name), value));
        } else {
            let arg_suffix = format_basic_options(Some(&cmd.options));
            general_lines.push(format!(
                "• `/{}{arg_suffix}` — {}",
                cmd.name, cmd.description
            ));
        }
    }

    if !general_lines.is_empty() {
        let value: String = general_lines.join("\n").chars().take(1024).collect();
        fields.push(EmbedField::new("General", value));
    }

    let mut builder = EmbedBuilder::new()
        .color(NEUTRAL_EMBED_COLOR)
        .title("Sport Reporter — Available Commands");

    if fields.is_empty() {
        builder = builder.description("No slash commands registered yet.");
    } else {
        builder = builder
            .description("Parameters in `<brackets>` are required; `[brackets]` are optional.")
            .fields(fields);
    }

    builder.build()
}

pub async fn handle_help_command(
    interaction: &dyn SlashInteraction,
    commands: &[Command],
) -> Result<(), BoxError> {
    let embed = build_help_embed(commands);
    interaction
        .reply(CommandReply::ephemeral_embeds(vec![embed]))
        .await
}
