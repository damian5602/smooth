"""Provision English channels and GitHub notifications. No resident process required."""
import argparse
import base64
import getpass
import json
import os
import re
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

REPO = "damian5602/smooth"
PROJECT = "https://github.com/" + REPO
ROUTES = {"updates": "release", "issues": "issues", "pull-requests": "pull_request"}
SECTIONS = {
    "Smooth | Information": {
        "start-here": "Welcome to Smooth. Read the guide and find features at " + PROJECT + "#readme",
        "updates": "Official builds, release notes and installers for this fork. " + PROJECT + "/releases/latest",
    },
    "Smooth | Development": {
        "issues": "GitHub bug reports and feature requests. " + PROJECT + "/issues",
        "pull-requests": "Code changes, reviews and merges. " + PROJECT + "/pulls",
    },
    "Smooth | Community": {
        "general": "Discuss Smooth and share tips.",
        "support": "Ask for help. Include your Smooth version and Windows build. Hide private data.",
        "ideas": "Discuss improvements before opening a feature request. " + PROJECT + "/issues/new/choose",
        "screenshots": "Share your layout. Hide names, private messages and access codes first.",
    },
    "Smooth | Lounge": {
        "off-topic": "Chat about life outside Smooth.",
        "art": "Share drawings, designs and works in progress. Credit the artist.",
        "wallpapers": "Share desktop wallpapers and live backgrounds with links to their creators.",
        "gaming": "Talk about games and find people to play with.",
        "music": "Share tracks and playlists from your favorite artists.",
    },
}


class SetupError(Exception):
    pass


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args):
        return None


def discord(token, path, body=None, method=None):
    data = None if body is None else json.dumps(body).encode()
    headers = {"Authorization": "Bot " + token, "Content-Type": "application/json",
               "User-Agent": f"DiscordBot ({PROJECT}, 1.0)"}
    request = urllib.request.Request("https://discord.com/api/v10/" + path, data, headers, method=method)
    for attempt in range(4):
        try:
            with urllib.request.build_opener(NoRedirect).open(request, timeout=20) as reply:
                return None if reply.status == 204 else json.load(reply)
        except urllib.error.HTTPError as error:
            if error.code == 429 and attempt < 3:
                time.sleep(min(60, float(error.headers.get("Retry-After", "3")) + 0.3))
                continue
            raise SetupError(f"Discord HTTP {error.code} on {path}. Check the bot token and guild permissions.") from None


def github(body=None):
    command = ["gh", "api", "--hostname", "github.com", f"repos/{REPO}/hooks"]
    if body is None:
        command += ["--paginate", "--slurp"]
    else:
        command += ["--method", "POST", "--input", "-"]
    result = subprocess.run(command, input=json.dumps(body).encode() if body else b"",
                            capture_output=True, timeout=40, env={k:v for k,v in os.environ.items() if k != "GH_DEBUG"})
    if result.returncode:
        raise SetupError("GitHub webhook request failed. Check gh authentication and repository access.")
    data = json.loads(result.stdout)
    return data if body else [hook for page in data for hook in page]


def single(matches, label):
    matches = list(matches)
    if len(matches) > 1:
        raise SetupError(f"Ambiguous {label}. Existing objects were left alone.")
    return matches[0] if matches else None


def configure(guild, application, api, hooks, report=print):
    bot = api("users/@me")
    if not bot.get("bot") or bot["id"] != application:
        raise SetupError("The token does not belong to the requested bot.")
    base = f"guilds/{guild}"
    if api(base)["id"] != guild:
        raise SetupError("Unexpected Discord server.")
    channels = api(base + "/channels")
    existing = hooks()
    feeds = {}

    def channel(name, kind, parent=None, topic=None):
        match = single((c for c in channels if c["name"] == name and c.get("parent_id") == parent), name)
        if match:
            if match["type"] != kind:
                raise SetupError(f"Conflicting channel type for {name}.")
            return match["id"]
        payload = {"name": name, "type": kind}
        if parent:
            payload.update(parent_id=parent, topic=topic)
        if name in ROUTES or name == "start-here":
            payload["permission_overwrites"] = [{"id": guild, "type": 0, "deny": "2048", "allow": "0"}]
        return api(base + "/channels", payload)["id"]

    for category, topics in SECTIONS.items():
        parent = channel(category, 4)
        for name, topic in topics.items():
            ident = channel(name, 0, parent, topic)
            if name in ROUTES:
                feeds[name] = ident
        report(f"Ready: {category}")

    for name, ident in feeds.items():
        event = ROUTES[name]
        endpoint = f"channels/{ident}/webhooks"
        hook = single((h for h in api(endpoint) if h["name"] == "Smooth" and h.get("user", {}).get("id") == application), name)
        if not hook:
            hook = api(endpoint, {"name": "Smooth"})
        if hook.get("channel_id") != ident or not re.fullmatch(r"\d+", hook["id"]) or not re.fullmatch(r"[\w.-]+", hook.get("token", "")):
            raise SetupError(f"Invalid incoming webhook for {name}.")
        url = f"https://discord.com/api/webhooks/{hook['id']}/{hook['token']}/github"
        match = single((h for h in existing if h["config"].get("url") == url), event)
        if not match:
            match = hooks({"name":"web", "active":True, "events":[event],
                           "config":{"url":url, "content_type":"json", "insecure_ssl":"0"}})
        if not match["active"] or match["events"] != [event] or match["config"].get("content_type") != "json":
            raise SetupError(f"Please review the existing {event} webhook.")
        report(f"Connected: {event} -> #{name}")


READ = (1 << 10) | (1 << 16)
DISCUSS = (1 << 11) | (1 << 6) | (1 << 38)
THREADS = (1 << 35) | (1 << 36)
COMMANDS = 1 << 31


def everyone(guild, channel, locked):
    old = next((o for o in channel.get("permission_overwrites", []) if o["id"] == guild), {})
    allow = READ if locked else READ | DISCUSS
    deny = DISCUSS | THREADS | COMMANDS if locked else 0
    return {"type": 0, "allow": str((int(old.get("allow", 0)) | allow) & ~deny),
            "deny": str((int(old.get("deny", 0)) | deny) & ~allow)}


def image_data(name):
    data = (Path(__file__).resolve().parents[1] / "docs" / "images" / f"smooth-{name}.png").read_bytes()
    return "data:image/png;base64," + base64.b64encode(data).decode("ascii")


def finish(guild, application, api, report, skip_avatars=False):
    base = f"guilds/{guild}"
    me = api("users/@me")
    if not me.get("bot") or me["id"] != application or api(base)["id"] != guild:
        raise SetupError("Check the bot and server IDs.")
    channels = api(base + "/channels")
    targets = []
    for category, topics in SECTIONS.items():
        parent = single((c for c in channels if c["name"] == category and c["type"] == 4), category)
        if not parent:
            raise SetupError("Missing " + category)
        for name in topics:
            channel = single((c for c in channels if c.get("parent_id") == parent["id"]
                              and c["name"] == name and c["type"] == 0), name)
            if not channel:
                raise SetupError("Missing #" + name)
            targets.append(channel)

    failed = []

    def apply(label, action):
        try:
            action()
            report("Verified: " + label)
        except SetupError as exc:
            failed.append(label)
            report(f"{label}: {exc}")

    def permissions(channel):
        locked = channel["name"] in ROUTES or channel["name"] == "start-here"
        desired = everyone(guild, channel, locked)
        path = "channels/" + channel["id"]
        previous = next((o for o in channel.get("permission_overwrites", []) if o["id"] == guild), {})
        if any(previous.get(k) != v for k,v in desired.items()):
            api(path + "/permissions/" + guild, desired, "PUT")
        current = api(path)["permission_overwrites"]
        if not any(o["id"] == guild and all(o.get(k) == v for k,v in desired.items()) for o in current):
            raise SetupError("Discord did not confirm the permission change.")
        if locked and any(o["id"] != guild and int(o["allow"]) & (DISCUSS | THREADS | COMMANDS) for o in current):
            raise SetupError("Another explicit role or member override allows interaction. Review manually.")

    for channel in targets:
        apply("#" + channel["name"], lambda: permissions(channel))

    avatar = image_data("bot")
    def picture(path, field, data):
        if not api(path, {field: data}, "PATCH").get(field):
            raise SetupError("Discord did not confirm the image.")

    apply("Server icon", lambda: picture(base, "icon", image_data("server")))
    if not skip_avatars:
        apply("Bot avatar", lambda: picture("users/@me", "avatar", avatar))
    for channel in ([] if skip_avatars else targets):
        if channel["name"] not in ROUTES:
            continue
        hooks = api(f"channels/{channel['id']}/webhooks")
        hook = single((h for h in hooks if h["name"] == "Smooth" and (h.get("user") or {}).get("id") == application), channel["name"])
        if not hook:
            raise SetupError("Missing Smooth webhook in #" + channel["name"])
        apply("Avatar #" + channel["name"], lambda: picture("webhooks/" + hook["id"], "avatar", avatar))
    if failed:
        raise SetupError("Needs attention: " + ", ".join(failed))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("guild", type=int)
    parser.add_argument("application", type=int)
    parser.add_argument("--finish", action="store_true", help="Apply channel permissions and the server, bot and webhook images.")
    parser.add_argument("--skip-avatars", action="store_true", help="Keep existing bot and webhook avatars.")
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--remember", action="store_true", help="Save a verified bot token in Windows Credential Manager.")
    group.add_argument("--replace-token", action="store_true", help="Prompt for and save a replacement token.")
    group.add_argument("--forget-token", action="store_true", help="Delete only this application's local token.")
    args = parser.parse_args()
    if sys.platform == "win32":
        import discord_credential as vault
    elif args.remember or args.replace_token or args.forget_token:
        raise SetupError("Saving a token requires Windows Credential Manager.")
    if args.forget_token:
        vault.forget(args.application)
        print("Removed the saved credential for this bot.")
        return
    print(f"Smooth | Discord server {args.guild} | Bot {args.application}")
    if args.finish:
        print("Apply channel permissions and the server, bot and webhook icons.")
    else:
        print(f"Create missing channels and connect release, issues and pull_request events from {REPO}.")
    token = vault.read(args.application) if sys.platform == "win32" and not args.replace_token else None
    save = not token and (args.remember or args.replace_token)
    if not token:
        if not sys.stdin.isatty():
            raise SetupError("Use an interactive console for the bot token.")
        if save:
            print("A verified token will be saved in Windows Credential Manager for this account.")
        token = getpass.getpass("Paste the Discord bot token here and press Enter (hidden): ").strip()
    if not token:
        raise SetupError("Cancelled.")
    def api(*args):
        return discord(token, *args)
    if save:
        bot = api("users/@me")
        if not bot.get("bot") or bot.get("id") != str(args.application):
            raise SetupError("Wrong bot. Nothing was saved.")
        vault.save(args.application, token)
        print("Saved in Windows Credential Manager.")
    if args.finish:
        status = Path(__file__).resolve().parents[1] / "target" / "discord-status.txt"
        status.parent.mkdir(exist_ok=True)
        with status.open("w", encoding="utf-8") as log:
            def report(message):
                print(message)
                print(message, file=log, flush=True)
            try:
                finish(str(args.guild), str(args.application), api, report, args.skip_avatars)
            except SetupError as exc:
                report(str(exc))
                raise
    else:
        configure(str(args.guild), str(args.application), api, github)
    print("Setup complete.")


if __name__ == "__main__":
    try:
        main()
    except SetupError as error:
        print(error, file=sys.stderr)
        sys.exit(1)
    except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError):
        sys.exit("Unexpected API response or connection failure. Check access and retry.")
    finally:
        if sys.stdin.isatty() and ("--remember" in sys.argv or "--replace-token" in sys.argv):
            try:
                input("Press Enter to close.")
            except EOFError:
                pass
