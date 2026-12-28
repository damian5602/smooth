import unittest

from discord_setup import ROUTES, SECTIONS, SetupError, configure, finish, DISCUSS, THREADS, READ


class SetupTests(unittest.TestCase):
    def setUp(self):
        self.channels = [{"id": "98", "name": "general", "type": 0}]
        self.webhooks = {}
        self.github = []
        self.log = []

    def api(self, path, body=None, method=None):
        if method == "PATCH":
            self.assertTrue(next(iter(body.values())).startswith("data:image/png;base64,"))
            return {key: "image" for key in body}
        if method == "PUT":
            self.assertRegex(path, r"^channels/\d+/permissions/23$")
            self.api("/".join(path.split("/")[:2]))["permission_overwrites"] = [dict(body, id="23")]
            return None
        if path.startswith("channels/") and path.count("/") == 1:
            return next(c for c in self.channels if c["id"] == path.split("/")[1])
        if path == "users/@me":
            return {"id": "12", "bot": True}
        if path == "guilds/23":
            return {"id": "23"}
        if path == "guilds/23/channels":
            if body is None:
                return self.channels
            result = dict(body, id=str(100 + len(self.channels)))
            self.channels.append(result)
            return result
        self.assertRegex(path, r"^channels/\d+/webhooks$")
        if body is None:
            return self.webhooks.get(path, [])
        ident = path.split("/")[1]
        hook = dict(body, channel_id=ident, id="7"+ident, user={"id":"12"}, token="example")
        self.webhooks.setdefault(path, []).append(hook)
        return hook

    def hooks(self, body=None):
        if body is None:
            return self.github
        self.github.append(body)
        return body

    def test_setup_twice_preserves_existing_channels(self):
        for _ in range(2):
            configure("23", "12", self.api, self.hooks, self.log.append)
        self.assertEqual(len(self.channels), 1 + sum(1 + len(t) for t in SECTIONS.values()))
        self.assertEqual(self.channels[0]["id"], "98")
        self.assertEqual(len(self.github), 3)
        self.assertEqual(len(self.webhooks), 3)
        for channel in self.channels:
            if channel["name"] in ROUTES:
                self.assertEqual(channel["permission_overwrites"][0]["deny"], "2048")
                hook = next(h for h in self.github if "/7"+channel["id"]+"/" in h["config"]["url"])
                self.assertEqual(hook["events"], [ROUTES[channel["name"]]])
                self.assertTrue(hook["config"]["url"].endswith("/github"))
        self.assertNotIn("example", str(self.log))

    def test_wrong_bot_stops_before_writing(self):
        with self.assertRaises(SetupError):
            configure("23", "11", self.api, self.hooks)
        self.assertEqual(len(self.channels), 1)
        self.assertFalse(self.github)

    def test_only_managed_channels_change(self):
        configure("23", "12", self.api, self.hooks, self.log.append)
        finish("23", "12", self.api, self.log.append)
        self.assertNotIn("permission_overwrites",self.channels[0])
        for channel in self.channels[1:]:
            if channel["type"] == 4:
                continue
            rule = channel["permission_overwrites"][0]
            self.assertEqual(int(rule["allow"]) & READ, READ)
            if channel["name"] in ROUTES or channel["name"] == "start-here":
                self.assertEqual(int(rule["deny"]) & (DISCUSS | THREADS), DISCUSS | THREADS)
            else:
                self.assertEqual(int(rule["allow"]) & DISCUSS, DISCUSS)


if __name__ == "__main__":
    unittest.main()
