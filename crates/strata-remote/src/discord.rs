//! Discord, through twilight: finding who and where the bot answers,
//! the private `strata` category and its channels, posting and settling
//! cards, and replying to clicks.
//!
//! The gateway connection only goes out; every click and slash command
//! comes back over it as `INTERACTION_CREATE` (no Interactions Endpoint
//! URL is set, so Discord sends them nowhere else). It needs no intents.

use std::sync::Arc;

use tokio::sync::mpsc;
use twilight_gateway::{Event, EventTypeFlags, Intents, Shard, ShardId, StreamExt as _};
use twilight_http::Client;
use twilight_model::application::command::{
    Command, CommandOption, CommandOptionType, CommandType,
};
use twilight_model::application::interaction::Interaction;
use twilight_model::channel::message::component::{Label, TextInput, TextInputStyle};
use twilight_model::channel::message::{AllowedMentions, Component, MessageFlags};
use twilight_model::channel::permission_overwrite::{PermissionOverwrite, PermissionOverwriteType};
use twilight_model::channel::ChannelType;
use twilight_model::guild::Permissions;
use twilight_model::http::attachment::Attachment;
use twilight_model::http::interaction::{
    InteractionResponse, InteractionResponseData, InteractionResponseType,
};
use twilight_model::id::marker::{
    ApplicationMarker, ChannelMarker, GuildMarker, MessageMarker, UserMarker,
};
use twilight_model::id::Id;

use crate::card::Card;
use crate::click::Owner;

/// The category every session's channel goes in.
pub const CATEGORY: &str = "strata";

/// What the bot needs in the server: see, send, attach, read back, and make
/// and delete its own channels.
const PERMISSIONS: Permissions = Permissions::VIEW_CHANNEL
    .union(Permissions::SEND_MESSAGES)
    .union(Permissions::ATTACH_FILES)
    .union(Permissions::READ_MESSAGE_HISTORY)
    .union(Permissions::MANAGE_CHANNELS);

/// The link that adds the bot to a server, with the permissions above.
pub fn install_link(app: u64) -> String {
    format!(
        "https://discord.com/oauth2/authorize?client_id={app}&scope=bot+applications.commands&permissions={}",
        PERMISSIONS.bits()
    )
}

/// Why the bot cannot be used, and the link that fixes it, if one does.
#[derive(Debug)]
pub struct SetupError {
    pub message: String,
    pub link: Option<String>,
}

impl SetupError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            link: None,
        }
    }
}

fn http(err: impl std::fmt::Display) -> String {
    format!("Discord: {err}")
}

/// The bot, set up: who it answers, where, and its category.
pub struct Discord {
    pub http: Arc<Client>,
    pub app: Id<ApplicationMarker>,
    pub owner: Owner,
    pub guild: Id<GuildMarker>,
    pub category: Id<ChannelMarker>,
    /// The bot's own user.
    pub bot: Id<UserMarker>,
    /// "strata#4821 in My server, answering @caleb".
    pub summary: String,
}

impl Discord {
    /// Finds the owner and the one server from the token alone, checks the
    /// server has nobody else in it, makes the category and the commands.
    pub async fn set_up(token: &str) -> Result<Self, SetupError> {
        let client = Arc::new(Client::new(token.to_owned()));
        let app = client
            .current_user_application()
            .await
            .map_err(|e| SetupError::new(format!("the token was refused ({e})")))?
            .model()
            .await
            .map_err(|e| SetupError::new(http_err(e)))?;
        // A team's app answers the team's owner.
        let owner = match (&app.team, &app.owner) {
            (Some(team), _) => team.owner_user_id,
            (None, Some(user)) => user.id,
            (None, None) => return Err(SetupError::new("the app has no owner to answer")),
        };
        let owner_name = match &app.owner {
            Some(user) if user.id == owner => user.name.clone(),
            _ => owner.to_string(),
        };
        let guilds = client
            .current_user_guilds()
            .await
            .map_err(|e| SetupError::new(http(e)))?
            .models()
            .await
            .map_err(|e| SetupError::new(http_err(e)))?;
        let guild = match guilds.as_slice() {
            [one] => one,
            [] => {
                return Err(SetupError {
                    message: "the bot is in no server: add it to yours".into(),
                    link: Some(install_link(app.id.get())),
                })
            }
            _ => {
                return Err(SetupError::new(
                    "the bot is in more than one server: remove it from all but yours",
                ))
            }
        };
        let full = client
            .guild(guild.id)
            .with_counts(true)
            .await
            .map_err(|e| SetupError::new(http(e)))?
            .model()
            .await
            .map_err(|e| SetupError::new(http_err(e)))?;
        if full.approximate_member_count.unwrap_or(0) > 2 {
            return Err(SetupError::new(format!(
                "\"{}\" has others in it: remote access needs a server of your own",
                full.name
            )));
        }
        let me = client
            .current_user()
            .await
            .map_err(|e| SetupError::new(http(e)))?
            .model()
            .await
            .map_err(|e| SetupError::new(http_err(e)))?;
        let mut discord = Self {
            http: client,
            app: app.id,
            owner: Owner {
                user: owner.get(),
                guild: guild.id.get(),
            },
            guild: guild.id,
            category: Id::new(1),
            bot: me.id,
            summary: format!("{} in {}, answering @{owner_name}", me.name, full.name),
        };
        discord.category = discord
            .ensure_category(me.id)
            .await
            .map_err(SetupError::new)?;
        discord.set_commands().await.map_err(SetupError::new)?;
        Ok(discord)
    }

    /// Only the bot and the owner see what it posts.
    fn private(&self, bot: Id<UserMarker>) -> Vec<PermissionOverwrite> {
        vec![
            PermissionOverwrite {
                allow: Permissions::empty(),
                deny: Permissions::VIEW_CHANNEL,
                id: self.guild.cast(),
                kind: PermissionOverwriteType::Role,
            },
            PermissionOverwrite {
                allow: PERMISSIONS - Permissions::MANAGE_CHANNELS,
                deny: Permissions::empty(),
                id: bot.cast(),
                kind: PermissionOverwriteType::Member,
            },
            PermissionOverwrite {
                allow: Permissions::VIEW_CHANNEL | Permissions::READ_MESSAGE_HISTORY,
                deny: Permissions::empty(),
                id: Id::<UserMarker>::new(self.owner.user).cast(),
                kind: PermissionOverwriteType::Member,
            },
        ]
    }

    async fn ensure_category(&self, bot: Id<UserMarker>) -> Result<Id<ChannelMarker>, String> {
        let channels = self
            .http
            .guild_channels(self.guild)
            .await
            .map_err(http)?
            .models()
            .await
            .map_err(http_err)?;
        if let Some(c) = channels
            .iter()
            .find(|c| c.kind == ChannelType::GuildCategory && c.name.as_deref() == Some(CATEGORY))
        {
            return Ok(c.id);
        }
        let overwrites = self.private(bot);
        let created = self
            .http
            .create_guild_channel(self.guild, CATEGORY)
            .kind(ChannelType::GuildCategory)
            .permission_overwrites(&overwrites)
            .await
            .map_err(http)?
            .model()
            .await
            .map_err(http_err)?;
        Ok(created.id)
    }

    /// `/status` and `/prompt`, for this server only, usable by nobody but
    /// the server's owner and administrators (`default_member_permissions`
    /// 0). The bridge checks the user anyway.
    async fn set_commands(&self) -> Result<(), String> {
        let command = |name: &str, description: &str, options: Vec<CommandOption>| Command {
            application_id: None,
            contexts: None,
            default_member_permissions: Some(Permissions::empty()),
            description: description.into(),
            description_localizations: None,
            #[allow(deprecated)]
            dm_permission: None,
            guild_id: None,
            id: None,
            integration_types: None,
            kind: CommandType::ChatInput,
            name: name.into(),
            name_localizations: None,
            nsfw: None,
            options,
            version: Id::new(1),
        };
        let text = CommandOption {
            autocomplete: None,
            channel_types: None,
            choices: None,
            description: "What to tell the agent".into(),
            description_localizations: None,
            file_types: None,
            kind: CommandOptionType::String,
            max_length: Some(4000),
            max_value: None,
            min_length: Some(1),
            min_value: None,
            name: "text".into(),
            name_localizations: None,
            options: None,
            required: Some(true),
        };
        let commands = [
            command("status", "What this channel's agent is doing", Vec::new()),
            command("prompt", "Send this channel's agent a prompt", vec![text]),
        ];
        self.http
            .interaction(self.app)
            .set_guild_commands(self.guild, &commands)
            .await
            .map_err(http)?;
        Ok(())
    }

    /// The channels in the category, with their topics (strata puts the
    /// agent's id there).
    pub async fn channels(&self) -> Result<Vec<(Id<ChannelMarker>, Option<String>)>, String> {
        let channels = self
            .http
            .guild_channels(self.guild)
            .await
            .map_err(http)?
            .models()
            .await
            .map_err(http_err)?;
        Ok(channels
            .into_iter()
            .filter(|c| c.parent_id == Some(self.category) && c.kind == ChannelType::GuildText)
            .map(|c| (c.id, c.topic))
            .collect())
    }

    /// A channel for one session, named after it, private like the
    /// category.
    pub async fn create_channel(
        &self,
        name: &str,
        topic: &str,
    ) -> Result<Id<ChannelMarker>, String> {
        let me = self
            .http
            .current_user()
            .await
            .map_err(http)?
            .model()
            .await
            .map_err(http_err)?;
        let overwrites = self.private(me.id);
        let channel = self
            .http
            .create_guild_channel(self.guild, name)
            .kind(ChannelType::GuildText)
            .parent_id(self.category)
            .topic(topic)
            .permission_overwrites(&overwrites)
            .await
            .map_err(http)?
            .model()
            .await
            .map_err(http_err)?;
        Ok(channel.id)
    }

    /// The bot's cards in `channel` that still have buttons: ones a bridge
    /// before this one posted and never settled. Settled lines have none.
    pub async fn unsettled_cards(
        &self,
        channel: Id<ChannelMarker>,
    ) -> Result<Vec<Id<MessageMarker>>, String> {
        fn has_button(c: &Component) -> bool {
            match c {
                Component::Button(_) | Component::SelectMenu(_) => true,
                Component::ActionRow(r) => r.components.iter().any(has_button),
                Component::Container(k) => k.components.iter().any(has_button),
                Component::Section(s) => has_button(&s.accessory),
                _ => false,
            }
        }
        let messages = self
            .http
            .channel_messages(channel)
            .limit(100)
            .await
            .map_err(http)?
            .models()
            .await
            .map_err(http_err)?;
        Ok(messages
            .into_iter()
            .filter(|m| m.author.id == self.bot && m.components.iter().any(has_button))
            .map(|m| m.id)
            .collect())
    }

    pub async fn delete_message(
        &self,
        channel: Id<ChannelMarker>,
        message: Id<MessageMarker>,
    ) -> Result<(), String> {
        self.http
            .delete_message(channel, message)
            .await
            .map_err(http)?;
        Ok(())
    }

    pub async fn delete_channel(&self, channel: Id<ChannelMarker>) -> Result<(), String> {
        self.http.delete_channel(channel).await.map_err(http)?;
        Ok(())
    }

    /// Posts a card. Returns the message and its fingerprint.
    pub async fn post(
        &self,
        channel: Id<ChannelMarker>,
        card: &Card,
    ) -> Result<(Id<MessageMarker>, String), String> {
        let files: Vec<Attachment> = card
            .file
            .iter()
            .map(|(name, text)| Attachment::from_bytes(name.clone(), text.as_bytes().to_vec(), 0))
            .collect();
        let none = AllowedMentions::default();
        let message = self
            .http
            .create_message(channel)
            .flags(MessageFlags::IS_COMPONENTS_V2)
            .allowed_mentions(Some(&none))
            .components(&card.components)
            .attachments(&files)
            .await
            .map_err(http)?
            .model()
            .await
            .map_err(http_err)?;
        // The fingerprint of the message as Discord keeps it, so a click
        // (which carries the message as Discord sends it) compares like with
        // like, whatever Discord normalises.
        let attachments: Vec<u64> = message.attachments.iter().map(|a| a.id.get()).collect();
        Ok((
            message.id,
            crate::card::fingerprint(&message.components, &attachments),
        ))
    }

    /// Replaces a card with its settled line. A card that carried a file is
    /// deleted and the line posted silently in its place, so the file does
    /// not stay on Discord.
    pub async fn settle(
        &self,
        channel: Id<ChannelMarker>,
        message: Id<MessageMarker>,
        had_file: bool,
        components: &[Component],
    ) -> Result<(), String> {
        let none = AllowedMentions::default();
        if had_file {
            self.http
                .delete_message(channel, message)
                .await
                .map_err(http)?;
            self.http
                .create_message(channel)
                .flags(MessageFlags::IS_COMPONENTS_V2 | MessageFlags::SUPPRESS_NOTIFICATIONS)
                .allowed_mentions(Some(&none))
                .components(components)
                .await
                .map_err(http)?;
        } else {
            self.http
                .update_message(channel, message)
                .allowed_mentions(Some(&none))
                .components(Some(components))
                .await
                .map_err(http)?;
        }
        Ok(())
    }

    /// Replies to an interaction.
    pub async fn respond(
        &self,
        interaction: &Interaction,
        response: &InteractionResponse,
    ) -> Result<(), String> {
        self.http
            .interaction(self.app)
            .create_response(interaction.id, &interaction.token, response)
            .await
            .map_err(http)?;
        Ok(())
    }
}

fn http_err(err: impl std::fmt::Display) -> String {
    format!("Discord sent something unreadable: {err}")
}

/// A reply only the clicker sees.
pub fn ephemeral(components: Vec<Component>) -> InteractionResponse {
    InteractionResponse {
        kind: InteractionResponseType::ChannelMessageWithSource,
        data: Some(InteractionResponseData {
            allowed_mentions: Some(AllowedMentions::default()),
            components: Some(components),
            flags: Some(MessageFlags::EPHEMERAL | MessageFlags::IS_COMPONENTS_V2),
            ..InteractionResponseData::default()
        }),
    }
}

/// The card the click came from, replaced in place.
pub fn update(components: Vec<Component>) -> InteractionResponse {
    InteractionResponse {
        kind: InteractionResponseType::UpdateMessage,
        data: Some(InteractionResponseData {
            allowed_mentions: Some(AllowedMentions::default()),
            components: Some(components),
            ..InteractionResponseData::default()
        }),
    }
}

/// Acknowledged; the card changes later.
pub fn deferred_update() -> InteractionResponse {
    InteractionResponse {
        kind: InteractionResponseType::DeferredUpdateMessage,
        data: None,
    }
}

/// A modal with one text field.
pub fn modal(custom_id: String, title: &str, label: &str) -> InteractionResponse {
    let field = Component::Label(Label {
        component: Box::new(Component::TextInput(TextInput {
            custom_id: "text".into(),
            id: None,
            #[allow(deprecated)]
            label: None,
            max_length: Some(4000),
            min_length: Some(1),
            placeholder: None,
            required: Some(true),
            style: TextInputStyle::Paragraph,
            value: None,
        })),
        description: None,
        id: None,
        label: label.into(),
    });
    InteractionResponse {
        kind: InteractionResponseType::Modal,
        data: Some(InteractionResponseData {
            custom_id: Some(custom_id),
            title: Some(title.into()),
            components: Some(vec![field]),
            ..InteractionResponseData::default()
        }),
    }
}

/// Runs the gateway, sending every interaction to `out` until the
/// connection fails for good (`Err`, with why) or `out` closes.
pub async fn gateway(token: String, out: mpsc::Sender<Interaction>) -> Result<(), String> {
    let mut shard = Shard::new(ShardId::ONE, token, Intents::empty());
    let wanted = EventTypeFlags::INTERACTION_CREATE | EventTypeFlags::READY;
    while let Some(item) = shard.next_event(wanted).await {
        match item {
            Ok(Event::InteractionCreate(interaction)) => {
                if out.send(interaction.0).await.is_err() {
                    return Ok(());
                }
            }
            Ok(Event::Ready(_)) => tracing::info!("connected to Discord"),
            Ok(_) => {}
            // The shard reconnects and resumes by itself; it only ends on a
            // close it cannot recover from (a bad token, say).
            Err(err) => tracing::warn!("Discord gateway: {err}"),
        }
    }
    Err("Discord closed the connection for good (is the token still valid?)".into())
}
