-- Remote access (agents/remote.rs): the others the user confirmed may stay
-- in the bot's server, by the server's id. A member not here (someone who
-- joined since, or any member of another server) makes setup refuse again.

CREATE TABLE remote_confirmed (
    guild TEXT NOT NULL,
    user TEXT NOT NULL,
    name TEXT NOT NULL,
    bot INTEGER NOT NULL,
    PRIMARY KEY (guild, user)
);
