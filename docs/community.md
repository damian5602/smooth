# Smooth community setup

[Join the Smooth Discord](https://discord.gg/CBC4t98Etr) to read announcements, get support and share your desktop. Read the [server rules in #start-here](https://discord.com/channels/1587235819360489576/1587237230563299469/1587241843974869093) before posting.

The Discord setup script is for maintainers of damian5602/smooth. It provisions the community server separately from the Windows app.

| Category | Channels | Members |
|---|---|---|
| Smooth \| Information | #start-here, #updates | Read |
| Smooth \| Development | #issues, #pull-requests | Read |
| Smooth \| Community | #general, #support, #ideas, #screenshots | Read and discuss |
| Smooth \| Lounge | #off-topic, #art, #wallpapers, #gaming, #music | Read and discuss |

The three GitHub webhooks route release, issue and pull request events independently. No continuously running bot process is needed.
Only the selected server and the channels in these categories are configured. Existing channels outside them remain unchanged.

## Setup

Use Python 3 and GitHub CLI with permission to manage repository webhooks. Invite the Smooth bot with View Channels,
Send Messages, Manage Channels and Manage Webhooks. Use the bot application ID and the server ID.

```powershell
python scripts/discord_setup.py SERVER_ID APPLICATION_ID --remember
python scripts/discord_setup.py SERVER_ID APPLICATION_ID --finish
```

The first command creates missing channels and connects GitHub. The second applies the channel permissions and icons.
The bot needs Manage Roles to change the channel permission overrides and Manage Server to update the server icon.
Grant these temporarily and remove them after setup. Server owners and administrators retain their Discord privileges.
The script reports conflicting explicit overrides for review. Members can still use reactions already present on a message.

## Token storage

Enter the bot token only at the hidden prompt. On Windows, `--remember` saves it after checking the application ID.
The credential is named `Smooth/DiscordBot/APPLICATION_ID` in Windows Credential Manager. Later runs use it automatically.
Keep the account secure because software running under that Windows account may also access the credential.

- Use `--replace-token` to validate and save a new token after a reset.
- Use `--forget-token` to remove this bot's local credential. To revoke the token, reset it in the Discord Developer Portal.
- Treat webhook URLs as secrets too. Each URL is stored in the repository's webhook settings. The bot token stays local.

Run `python -B scripts/test_discord_setup.py` to check the setup logic with simulated APIs.
