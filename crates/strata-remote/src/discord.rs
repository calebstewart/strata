//! Discord, through twilight: finding who and where the bot answers,
//! the private `strata` category and its channels, posting and settling
//! cards, and replying to clicks.
//!
//! The gateway connection only goes out; every click and slash command
//! comes back over it as `INTERACTION_CREATE` (no Interactions Endpoint
//! URL is set, so Discord sends them nowhere else). That needs no intents.
//! While typing from the phone is on, it also asks for the messages typed
//! in the server (GUILD_MESSAGES and the privileged MESSAGE_CONTENT), so a
//! message in a channel can be a prompt.

use std::collections::HashSet;
use std::sync::Arc;

use tokio::sync::mpsc;
use twilight_gateway::{Event, EventTypeFlags, Intents, Shard, ShardId, StreamExt as _};
use twilight_http::request::channel::reaction::RequestReactionType;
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
use twilight_model::http::channel_position::Position;
use twilight_model::http::interaction::{
    InteractionResponse, InteractionResponseData, InteractionResponseType,
};
use twilight_model::id::marker::{
    ApplicationMarker, ChannelMarker, GuildMarker, MessageMarker, UserMarker,
};
use twilight_model::id::Id;

use crate::card::Card;
use crate::click::Owner;
use crate::members::{self, Category, Confirmed, Kind, Other, Verdict};

/// The category every session's channel goes in.
pub const CATEGORY: &str = "strata";
/// The category the intake channels go in, one per project, above it.
pub const INTAKE_CATEGORY: &str = "strata intake";

/// What the bot needs in the server: see, send, attach, read back, react
/// to what you type, and make and delete its own channels.
const PERMISSIONS: Permissions = Permissions::VIEW_CHANNEL
    .union(Permissions::SEND_MESSAGES)
    .union(Permissions::ATTACH_FILES)
    .union(Permissions::READ_MESSAGE_HISTORY)
    .union(Permissions::ADD_REACTIONS)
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
    /// The server has others in it: the server and who, for the owner to
    /// confirm.
    pub found: Option<Found>,
}

/// Who else setup found in the server.
#[derive(Debug)]
pub struct Found {
    pub server: Id<GuildMarker>,
    pub name: String,
    pub others: Vec<Other>,
}

impl SetupError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            link: None,
            found: None,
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
    pub intake_category: Id<ChannelMarker>,
    /// The bot's own user.
    pub bot: Id<UserMarker>,
    /// "strata#4821 in My server, answering @caleb".
    pub summary: String,
    /// The bot cannot add reactions (an install from before they were
    /// asked for): typing works, without them.
    pub no_reactions: bool,
}

impl Discord {
    /// Finds the owner and the one server from the token alone, checks the
    /// server has nobody else in it but those the owner confirmed, makes
    /// the categories and the commands.
    pub async fn set_up(token: &str, confirmed: Option<&Confirmed>) -> Result<Self, SetupError> {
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
                    found: None,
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
        let me = client
            .current_user()
            .await
            .map_err(|e| SetupError::new(http(e)))?
            .model()
            .await
            .map_err(|e| SetupError::new(http_err(e)))?;
        // What the bot may do in the server, from its roles.
        let member = client
            .guild_member(guild.id, me.id)
            .await
            .map_err(|e| SetupError::new(http(e)))?
            .model()
            .await
            .map_err(|e| SetupError::new(http_err(e)))?;
        let granted = full
            .roles
            .iter()
            .filter(|r| r.id.get() == guild.id.get() || member.roles.contains(&r.id))
            .fold(Permissions::empty(), |all, r| all | r.permissions);
        let no_reactions = !granted.contains(Permissions::ADMINISTRATOR)
            && !granted.contains(Permissions::ADD_REACTIONS);
        let with = check_members(&client, &full, owner, me.id, confirmed).await?;
        let mut discord = Self {
            http: client,
            app: app.id,
            owner: Owner {
                user: owner.get(),
                guild: guild.id.get(),
            },
            guild: guild.id,
            category: Id::new(1),
            intake_category: Id::new(1),
            bot: me.id,
            summary: format!(
                "{} in {}, answering @{owner_name}{}",
                me.name,
                full.name,
                members::with(&with)
            ),
            no_reactions,
        };
        let mut categories = discord.categories().await.map_err(SetupError::new)?;
        let host = members::this_host();
        let intake = discord
            .ensure_category(&mut categories, Kind::Intake, &host)
            .await
            .map_err(SetupError::new)?;
        let sessions = discord
            .ensure_category(&mut categories, Kind::Sessions, &host)
            .await
            .map_err(SetupError::new)?;
        discord.intake_category = Id::new(intake.id);
        discord.category = Id::new(sessions.id);
        // Its intakes above its sessions, wherever another bot's are.
        if intake.position > sessions.position {
            let positions = [
                Position::from((discord.intake_category, sessions.position as u64)),
                Position::from((discord.category, intake.position as u64)),
            ];
            if let Err(err) = discord
                .http
                .update_guild_channel_positions(discord.guild, &positions)
                .await
            {
                tracing::warn!("cannot order the categories: {err}");
            }
        }
        discord.set_commands().await.map_err(SetupError::new)?;
        Ok(discord)
    }

    /// Only the bot and the owner see what it posts.
    fn private(&self, bot: Id<UserMarker>) -> Vec<PermissionOverwrite> {
        // Discord refuses an overwrite that allows what the bot itself
        // lacks: an install from before reactions leaves them out.
        let mut allow = PERMISSIONS - Permissions::MANAGE_CHANNELS;
        if self.no_reactions {
            allow -= Permissions::ADD_REACTIONS;
        }
        vec![
            PermissionOverwrite {
                allow: Permissions::empty(),
                deny: Permissions::VIEW_CHANNEL,
                id: self.guild.cast(),
                kind: PermissionOverwriteType::Role,
            },
            PermissionOverwrite {
                allow,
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

    /// The server's categories, with which are this bot's.
    async fn categories(&self) -> Result<Vec<Category>, String> {
        let channels = self
            .http
            .guild_channels(self.guild)
            .await
            .map_err(http)?
            .models()
            .await
            .map_err(http_err)?;
        Ok(channels
            .iter()
            .filter(|c| c.kind == ChannelType::GuildCategory)
            .map(|c| Category {
                id: c.id.get(),
                name: c.name.clone().unwrap_or_default(),
                position: c.position.unwrap_or(0),
                ours: self.made(c),
            })
            .collect())
    }

    /// The bot made `channel`: its own member overwrite is on it. Another
    /// bot's channels, in the same server, are not.
    fn made(&self, channel: &twilight_model::channel::Channel) -> bool {
        channel.permission_overwrites.iter().flatten().any(|o| {
            o.kind == PermissionOverwriteType::Member
                && o.id.get() == self.bot.get()
                && o.allow.contains(Permissions::VIEW_CHANNEL)
        })
    }

    /// This bot's category of `kind`, made if it has none (and added to
    /// `categories`).
    async fn ensure_category(
        &self,
        categories: &mut Vec<Category>,
        kind: Kind,
        host: &str,
    ) -> Result<Category, String> {
        if let Some(c) = members::ours(categories, kind) {
            return Ok(c.clone());
        }
        let name = members::new_name(categories, kind, host);
        let overwrites = self.private(self.bot);
        let created = self
            .http
            .create_guild_channel(self.guild, &name)
            .kind(ChannelType::GuildCategory)
            .permission_overwrites(&overwrites)
            .await
            .map_err(http)?
            .model()
            .await
            .map_err(http_err)?;
        let c = Category {
            id: created.id.get(),
            name,
            position: created.position.unwrap_or(i32::MAX),
            ours: true,
        };
        categories.push(c.clone());
        Ok(c)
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

    /// The channels in both categories, with their topics (strata puts the
    /// agent's id there, or `intake:<project>`).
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
            .filter(|c| {
                c.kind == ChannelType::GuildText
                    && (c.parent_id == Some(self.category)
                        || c.parent_id == Some(self.intake_category))
                    // Only its own, even in a category it shares.
                    && self.made(c)
            })
            .map(|c| (c.id, c.topic))
            .collect())
    }

    /// A channel for one session (or a project's intake, in the intake
    /// category), named after it, private like the category.
    pub async fn create_channel(
        &self,
        name: &str,
        topic: &str,
        intake: bool,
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
            .parent_id(if intake {
                self.intake_category
            } else {
                self.category
            })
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
    /// before this one posted and never settled. Settled lines have none,
    /// and a relayed reply's "Open at desk" (`od:`) does not count: it stays.
    pub async fn unsettled_cards(
        &self,
        channel: Id<ChannelMarker>,
    ) -> Result<Vec<Id<MessageMarker>>, String> {
        fn has_button(c: &Component) -> bool {
            match c {
                Component::Button(b) => !b
                    .custom_id
                    .as_deref()
                    .is_some_and(|id| crate::posts::marker_of(id).is_some()),
                Component::SelectMenu(_) => true,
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

    /// The item the newest relayed reply in `channel` covered (its "Open
    /// at desk" button's id), where a catch-up starts.
    pub async fn last_marker(&self, channel: Id<ChannelMarker>) -> Result<Option<String>, String> {
        fn marker(c: &Component) -> Option<String> {
            match c {
                Component::Button(b) => b
                    .custom_id
                    .as_deref()
                    .and_then(crate::posts::marker_of)
                    .map(str::to_owned),
                Component::ActionRow(r) => r.components.iter().find_map(marker),
                Component::Container(k) => k.components.iter().find_map(marker),
                Component::Section(s) => marker(&s.accessory),
                _ => None,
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
        // Newest first.
        Ok(messages
            .iter()
            .filter(|m| m.author.id == self.bot)
            .find_map(|m| m.components.iter().find_map(marker)))
    }

    /// Posts a message the relay built. Returns its id.
    pub async fn send(
        &self,
        channel: Id<ChannelMarker>,
        message: &crate::posts::Message,
        reply_to: Option<Id<MessageMarker>>,
    ) -> Result<Id<MessageMarker>, String> {
        let files: Vec<Attachment> = message
            .file
            .iter()
            .map(|(name, text)| Attachment::from_bytes(name.clone(), text.as_bytes().to_vec(), 0))
            .collect();
        let none = AllowedMentions::default();
        let mut flags = MessageFlags::IS_COMPONENTS_V2;
        if message.silent {
            flags |= MessageFlags::SUPPRESS_NOTIFICATIONS;
        }
        let mut create = self
            .http
            .create_message(channel)
            .flags(flags)
            .allowed_mentions(Some(&none))
            .components(&message.components)
            .attachments(&files);
        if let Some(to) = reply_to {
            create = create.reply(to).fail_if_not_exists(false);
        }
        let posted = create
            .await
            .map_err(http)?
            .model()
            .await
            .map_err(http_err)?;
        Ok(posted.id)
    }

    /// Posts a card the relay built, with its fingerprint (a proposal).
    pub async fn send_card(
        &self,
        channel: Id<ChannelMarker>,
        message: &crate::posts::Message,
    ) -> Result<(Id<MessageMarker>, String), String> {
        let files: Vec<Attachment> = message
            .file
            .iter()
            .map(|(name, text)| Attachment::from_bytes(name.clone(), text.as_bytes().to_vec(), 0))
            .collect();
        let none = AllowedMentions::default();
        let posted = self
            .http
            .create_message(channel)
            .flags(MessageFlags::IS_COMPONENTS_V2)
            .allowed_mentions(Some(&none))
            .components(&message.components)
            .attachments(&files)
            .await
            .map_err(http)?
            .model()
            .await
            .map_err(http_err)?;
        let attachments: Vec<u64> = posted.attachments.iter().map(|a| a.id.get()).collect();
        Ok((
            posted.id,
            crate::card::fingerprint(&posted.components, &attachments),
        ))
    }

    /// Edits a message the relay posted (the working line).
    pub async fn edit(
        &self,
        channel: Id<ChannelMarker>,
        message: Id<MessageMarker>,
        components: &[Component],
    ) -> Result<(), String> {
        let none = AllowedMentions::default();
        self.http
            .update_message(channel, message)
            .allowed_mentions(Some(&none))
            .components(Some(components))
            .await
            .map_err(http)?;
        Ok(())
    }

    /// Reacts to a message (one of the owner's, sent as a prompt).
    pub async fn react(
        &self,
        channel: Id<ChannelMarker>,
        message: Id<MessageMarker>,
        emoji: &str,
    ) -> Result<(), String> {
        if self.no_reactions {
            return Ok(());
        }
        let emoji = RequestReactionType::Unicode { name: emoji };
        self.http
            .create_reaction(channel, message, &emoji)
            .await
            .map_err(http)?;
        Ok(())
    }

    /// Takes the bot's own reaction off a message.
    pub async fn unreact(
        &self,
        channel: Id<ChannelMarker>,
        message: Id<MessageMarker>,
        emoji: &str,
    ) -> Result<(), String> {
        if self.no_reactions {
            return Ok(());
        }
        let emoji = RequestReactionType::Unicode { name: emoji };
        self.http
            .delete_current_user_reaction(channel, message, &emoji)
            .await
            .map_err(http)?;
        Ok(())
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

/// Who else is in the server, and whether setup may go on: the others to
/// name in the summary, or why not (with them, to confirm).
///
/// Everyone is listed when the app has the Server Members Intent. Without
/// it, bots are known by the role Discord gives each (`tags.bot_id`), and
/// the member count says how many more there are; those can't be named,
/// so setup refuses until the intent is on or they leave.
async fn check_members(
    client: &Client,
    full: &twilight_model::guild::Guild,
    owner: Id<UserMarker>,
    me: Id<UserMarker>,
    confirmed: Option<&Confirmed>,
) -> Result<Vec<Other>, SetupError> {
    let count = full.approximate_member_count.unwrap_or(0);
    // One member, the owner, needs no intent.
    let owner_in = match client.guild_member(full.id, owner).await {
        Ok(_) => true,
        Err(e) if status_of(&e) == Some(404) => false,
        Err(e) => return Err(SetupError::new(http(e))),
    };
    if !owner_in {
        return Err(SetupError::new(format!(
            "you are not in \"{}\": remote access answers only you, in your own server",
            full.name
        )));
    }
    if count <= 2 {
        // The owner and this bot.
        return Ok(Vec::new());
    }
    let admin_roles: HashSet<_> = full
        .roles
        .iter()
        .filter(|r| r.permissions.contains(Permissions::ADMINISTRATOR))
        .map(|r| r.id)
        .collect();
    let everyone_admin = admin_roles.contains(&full.id.cast());
    let admin = |id: Id<UserMarker>, roles: &[Id<twilight_model::id::marker::RoleMarker>]| {
        everyone_admin || id == full.owner_id || roles.iter().any(|r| admin_roles.contains(r))
    };
    let (others, unnamed) = match client.guild_members(full.id).limit(1000).await {
        Ok(response) => {
            let list = response
                .models()
                .await
                .map_err(|e| SetupError::new(http_err(e)))?;
            let others: Vec<Other> = list
                .iter()
                .filter(|m| m.user.id != owner && m.user.id != me)
                .map(|m| Other {
                    id: m.user.id.get(),
                    name: m
                        .nick
                        .clone()
                        .or_else(|| m.user.global_name.clone())
                        .unwrap_or_else(|| m.user.name.clone()),
                    bot: m.user.bot,
                    admin: admin(m.user.id, &m.roles),
                    confirmed: false,
                })
                .collect();
            // A server past a thousand members: the rest are unnamed.
            let unnamed = members::unnamed(count, true, others.len());
            (others, if list.len() < 1000 { 0 } else { unnamed })
        }
        Err(e) if status_of(&e) == Some(403) => {
            let mut bots = Vec::new();
            for role in full.roles.iter().filter(|r| r.managed) {
                let Some(id) = role.tags.as_ref().and_then(|t| t.bot_id) else {
                    continue;
                };
                if id == me || id == owner {
                    continue;
                }
                let name = match client.user(id).await {
                    Ok(r) => r.model().await.map(|u| u.name).unwrap_or(role.name.clone()),
                    Err(_) => role.name.clone(),
                };
                bots.push(Other {
                    id: id.get(),
                    name,
                    bot: true,
                    admin: everyone_admin
                        || id == full.owner_id
                        || role.permissions.contains(Permissions::ADMINISTRATOR),
                    confirmed: false,
                });
            }
            let unnamed = members::unnamed(count, true, bots.len());
            (bots, unnamed)
        }
        Err(e) => return Err(SetupError::new(http(e))),
    };
    let found = |others: Vec<Other>| {
        Some(Found {
            server: full.id,
            name: full.name.clone(),
            others,
        })
    };
    match members::check(full.id.get(), others, unnamed, confirmed) {
        Verdict::Go(others) => Ok(others),
        // More than the dialog can list: they could never all be
        // confirmed, so none are offered.
        Verdict::Ask(others) if others.len() > members::MAX_LISTED => Err(SetupError::new(format!(
            "\"{}\" has {} others in it, too many to confirm: remote access needs a server of your own",
            full.name,
            others.len()
        ))),
        Verdict::Ask(others) => Err(SetupError {
            message: format!(
                "\"{}\" has others in it: confirm them to go on, or remove them",
                full.name
            ),
            link: None,
            found: found(others),
        }),
        // Not even the bots it could name are offered: nobody unnamed
        // can be confirmed, so there is nothing to go on with.
        Verdict::Unnamed(count) => Err(SetupError {
            message: format!(
                "\"{}\" has {count} {} strata can't name: turn on Server Members Intent \
                 (the Bot tab) so it can show who, or remove them",
                full.name,
                if count == 1 { "member" } else { "members" }
            ),
            link: None,
            found: None,
        }),
    }
}

/// The HTTP status Discord answered with, if it answered.
fn status_of(err: &twilight_http::Error) -> Option<u16> {
    match err.kind() {
        twilight_http::error::ErrorType::Response { status, .. } => Some(status.get()),
        _ => None,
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

/// What the gateway brings in.
#[derive(Debug)]
pub enum Incoming {
    Interaction(Box<Interaction>),
    /// A message typed in the server.
    Message(Box<twilight_model::channel::Message>),
    /// A message edited.
    Edited(Box<twilight_model::channel::Message>),
    /// Discord refused the message intents (close code 4014): Message
    /// Content Intent is off in the Developer Portal. The gateway goes on
    /// without them.
    NoMessages,
}

/// Discord's close code for intents the app may not ask for.
const DISALLOWED_INTENTS: u16 = 4014;

/// Runs the gateway, sending what comes in to `out` until the connection
/// fails for good (`Err`, with why) or `out` closes. With `messages`, it
/// also asks for the messages typed in the server.
pub async fn gateway(
    token: String,
    messages: bool,
    out: mpsc::Sender<Incoming>,
) -> Result<(), String> {
    let mut messages = messages;
    loop {
        let intents = if messages {
            Intents::GUILD_MESSAGES | Intents::MESSAGE_CONTENT
        } else {
            Intents::empty()
        };
        let mut shard = Shard::new(ShardId::ONE, token.clone(), intents);
        let mut wanted = EventTypeFlags::INTERACTION_CREATE | EventTypeFlags::READY;
        if messages {
            wanted |= EventTypeFlags::MESSAGE_CREATE | EventTypeFlags::MESSAGE_UPDATE;
        }
        let mut refused = false;
        while let Some(item) = shard.next_event(wanted).await {
            let incoming = match item {
                Ok(Event::InteractionCreate(i)) => Incoming::Interaction(Box::new(i.0)),
                Ok(Event::MessageCreate(m)) => Incoming::Message(Box::new(m.message)),
                Ok(Event::MessageUpdate(m)) => Incoming::Edited(Box::new((*m).0)),
                Ok(Event::Ready(_)) => {
                    tracing::info!("connected to Discord");
                    continue;
                }
                Ok(Event::GatewayClose(Some(frame))) if frame.code == DISALLOWED_INTENTS => {
                    refused = true;
                    break;
                }
                Ok(_) => continue,
                // The shard reconnects and resumes by itself; it only ends
                // on a close it cannot recover from (a bad token, say).
                Err(err) => {
                    tracing::warn!("Discord gateway: {err}");
                    continue;
                }
            };
            if out.send(incoming).await.is_err() {
                return Ok(());
            }
        }
        if !refused || !messages {
            break;
        }
        messages = false;
        if out.send(Incoming::NoMessages).await.is_err() {
            return Ok(());
        }
    }
    Err("Discord closed the connection for good (is the token still valid?)".into())
}
