# /// script
# requires-python = ">=3.10"
# dependencies = ["wsgidav==4.3.*", "cheroot", "pycryptodome"]
# ///
"""Servers for the tests that need one: a real WebDAV server (WsgiDAV), and
stand-ins for Nextcloud, Microsoft Graph, Google Drive, and MEGA that follow their documentation.

    uv run tests/servers.py cargo +stable-x86_64-pc-windows-msvc test --target x86_64-pc-windows-msvc -- --ignored

Runs the command with the addresses in its environment. Everything stays on
this PC and in a temporary folder.
"""
import base64, datetime, hashlib, http.server, json, os, pathlib, re, shutil, subprocess, sys, tempfile, threading, time, urllib.parse, uuid
from email.utils import formatdate
from xml.sax.saxutils import escape

from cheroot import wsgi
from Crypto.Cipher import AES
from Crypto.PublicKey import RSA
from wsgidav.wsgidav_app import WsgiDAVApp

root = pathlib.Path(tempfile.mkdtemp(prefix="ltf-servers-"))
lock = threading.RLock()


class Base(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    busy = 0

    def log_message(self, *_):
        pass

    def answer(self, status, body=b"", kind="application/json", **headers):
        if isinstance(body, (dict, list)):
            body = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Content-Type", kind)
        for name, value in headers.items():
            self.send_header(name.replace("_", "-"), value)
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(body)

    def any(self):
        length = int(self.headers.get("Content-Length") or 0)
        self.body = self.rfile.read(length)
        if len(self.body) != length:
            self.close_connection = True
            return
        # Now and then too busy, as real ones are.
        Base.busy += 1
        if Base.busy % 97 == 0:
            return self.answer(429, Retry_After="1")
        with lock:
            self.handle_it()

    do_GET = do_PUT = do_POST = do_PATCH = do_DELETE = do_PROPFIND = do_MKCOL = do_MOVE = any

    def content(self, data):
        """The whole of a file or the part that was asked for."""
        wanted = re.fullmatch(r"bytes=(\d+)-(\d+)", self.headers.get("Range") or "")
        if not wanted:
            return self.answer(200, data, "application/octet-stream")
        start, end = int(wanted[1]), int(wanted[2])
        if start >= len(data):
            return self.answer(416)
        self.answer(206, data[start:end + 1], "application/octet-stream", Content_Range=f"bytes {start}-{min(end, len(data) - 1)}/{len(data)}")

    def basic(self, user, password):
        return self.headers.get("Authorization") == "Basic " + base64.b64encode(f"{user}:{password}".encode()).decode()


class Nextcloud(Base):
    """Sign-in flow v2, account data, WebDAV, and chunked upload v2."""
    polls = 0
    etags = {}

    def file(self, address):
        path = urllib.parse.unquote(urllib.parse.urlsplit(address).path)
        match = re.fullmatch(r"/remote\.php/dav/(files|uploads)/user(/.*)?", path)
        return root / "nextcloud" / match[1] / (match[2] or "").strip("/") if match else None

    def etag(self, file):
        stat = file.stat()
        return '"' + hashlib.md5(f"{file}{stat.st_mtime_ns}{stat.st_size}{self.etags.get(file)}".encode()).hexdigest() + '"'

    def write(self, file, data):
        file.write_bytes(data)
        Nextcloud.etags[file] = uuid.uuid4().hex
        headers = {}
        if self.headers.get("X-OC-Mtime"):
            stamp = int(self.headers["X-OC-Mtime"])
            os.utime(file, (stamp, stamp))
            headers["X_OC_Mtime"] = "accepted"
        return headers

    def handle_it(self):
        base = f"http://127.0.0.1:{self.server.server_port}"
        if self.path == "/status.php":
            return self.answer(200, {"installed": True, "productname": "Nextcloud", "version": "30.0.0.0"})
        if self.path == "/index.php/login/v2":
            return self.answer(200, {"poll": {"token": "tok", "endpoint": base + "/login/v2/poll"}, "login": base + "/login/v2/flow/abc"})
        if self.path == "/login/v2/poll":
            Nextcloud.polls += 1
            if self.body != b"token=tok" or Nextcloud.polls < 2:
                return self.answer(404, [])
            return self.answer(200, {"server": "http://inside.invalid", "loginName": "me@example.com", "appPassword": "app-secret"})
        if not self.basic("me@example.com", "app-secret"):
            return self.answer(401)
        if self.path.startswith("/ocs/v2.php/cloud/user"):
            good = self.headers.get("OCS-APIRequest") == "true"
            return self.answer(200 if good else 412, {"ocs": {"data": {"id": "user"}}})
        file = self.file(self.path)
        if not file:
            return self.answer(404)
        verb = self.command
        if verb == "MKCOL":
            if file.exists():
                return self.answer(405)
            if not file.parent.exists():
                return self.answer(409)
            file.mkdir()
            return self.answer(201)
        if verb == "PUT":
            if not file.parent.exists():
                return self.answer(409)
            return self.answer(201, **self.write(file, self.body))
        if verb == "MOVE" and file.name == ".file":
            parts = sorted(part for part in file.parent.iterdir())
            data = b"".join(part.read_bytes() for part in parts)
            if len(data) != int(self.headers["OC-Total-Length"]):
                return self.answer(400)
            headers = self.write(self.file(self.headers["Destination"]), data)
            shutil.rmtree(file.parent)
            return self.answer(201, **headers)
        if not file.exists():
            return self.answer(404)
        if verb == "MOVE":
            target = self.file(self.headers["Destination"])
            if target.exists() and self.headers.get("Overwrite") == "F":
                return self.answer(412)
            os.replace(file, target)
            return self.answer(201)
        if verb == "DELETE":
            shutil.rmtree(file) if file.is_dir() else file.unlink()
            return self.answer(204)
        if verb == "GET":
            return self.content(file.read_bytes())
        if verb == "PROPFIND" and b"quota-used-bytes" in self.body:
            free = 0 if (root / "full").exists() else 9000000000
            text = f'<d:multistatus xmlns:d="DAV:"><d:response><d:propstat><d:prop><d:quota-available-bytes>{free}</d:quota-available-bytes><d:quota-used-bytes>1000000000</d:quota-used-bytes></d:prop></d:propstat></d:response></d:multistatus>'
            return self.answer(207, text.encode(), "application/xml")
        if verb == "PROPFIND":
            items = [file] + (sorted(file.iterdir()) if self.headers["Depth"] == "1" and file.is_dir() else [])
            text = '<?xml version="1.0"?><d:multistatus xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns">'
            for item in items:
                name = item.relative_to(root / "nextcloud/files").as_posix()
                href = "/remote.php/dav/files/user/" + ("" if name == "." else urllib.parse.quote(name) + ("/" if item.is_dir() else ""))
                stat = item.stat()
                kind = "<d:collection/>" if item.is_dir() else ""
                size = "" if item.is_dir() else f"<d:getcontentlength>{stat.st_size}</d:getcontentlength>"
                text += (f"<d:response><d:href>{escape(href)}</d:href><d:propstat><d:prop><d:resourcetype>{kind}</d:resourcetype>{size}"
                         f"<d:getlastmodified>{formatdate(stat.st_mtime, usegmt=True)}</d:getlastmodified><d:getetag>{escape(self.etag(item))}</d:getetag>"
                         "</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>")
            return self.answer(207, (text + "</d:multistatus>").encode(), "application/xml")
        self.answer(405)


def stamp(time=None):
    return (time or datetime.datetime.now(datetime.timezone.utc)).strftime("%Y-%m-%dT%H:%M:%SZ")


class Graph(Base):
    """The part of Microsoft Graph and its sign-in that the app uses."""
    items = {"root": {"id": "root", "name": "root", "folder": {}, "parent": None}}
    sessions, codes, refresh, access = {}, {}, set(), set()

    def show(self, item):
        view = {key: item[key] for key in ("id", "name", "folder", "size", "file", "cTag", "fileSystemInfo") if key in item}
        return view

    def inside(self, folder):
        return [item for item in Graph.items.values() if item["parent"] == folder["id"]]

    def child(self, folder, name):
        return next((item for item in self.inside(folder) if item["name"].lower() == name.lower()), None)

    def walk(self, path):
        item = Graph.items["root"]
        for part in filter(None, path.split("/")):
            item = item and self.child(item, part)
        return item

    def store(self, path, data, times, behavior):
        above, _, name = path.strip("/").rpartition("/")
        folder = self.walk(above)
        if not folder:
            return self.answer(404, {"error": {}})
        item = self.child(folder, name)
        if item and behavior == "fail":
            return self.answer(409, {"error": {}})
        new = not item
        item = item or {"id": "01" + uuid.uuid4().hex.upper(), "name": name, "parent": folder["id"], "file": {}}
        item.update(data=data, size=len(data), cTag='"c:{' + uuid.uuid4().hex + '},1"', fileSystemInfo=times or {"lastModifiedDateTime": stamp()})
        Graph.items[item["id"]] = item
        self.answer(201 if new else 200, self.show(item))
        # What SharePoint does to Office files.
        if name.endswith("0"):
            item["cTag"] = '"c:{' + uuid.uuid4().hex + '},2"'

    def tokens(self):
        access, refresh = uuid.uuid4().hex, uuid.uuid4().hex
        Graph.access.add(access)
        Graph.refresh.add(refresh)
        self.answer(200, {"access_token": access, "refresh_token": refresh, "expires_in": 3600})

    def handle_it(self):
        base = f"http://127.0.0.1:{self.server.server_port}"
        address = urllib.parse.urlsplit(self.path)
        query = dict(urllib.parse.parse_qsl(address.query))
        path = urllib.parse.unquote(address.path)
        if path == "/tenant/oauth2/v2.0/authorize":
            code = uuid.uuid4().hex
            Graph.codes[code] = (query["code_challenge"], query["redirect_uri"])
            assert query["code_challenge_method"] == "S256" and query["redirect_uri"].startswith("http://localhost:")
            return self.answer(302, Location=f"{query['redirect_uri']}/?code={code}&state={query['state']}")
        if path == "/tenant/oauth2/v2.0/token":
            form = dict(urllib.parse.parse_qsl(self.body.decode()))
            if form["grant_type"] == "authorization_code":
                challenge, redirect = Graph.codes.pop(form["code"])
                proof = base64.urlsafe_b64encode(hashlib.sha256(form["code_verifier"].encode()).digest()).decode().rstrip("=")
                if (proof, form["redirect_uri"]) == (challenge, redirect):
                    return self.tokens()
            elif form["refresh_token"] in Graph.refresh:
                Graph.refresh.remove(form["refresh_token"])
                return self.tokens()
            return self.answer(400, {"error": "invalid_grant", "error_description": "AADSTS70000: No."})
        if path.startswith("/upload/"):
            session = Graph.sessions.get(path)
            if self.headers.get("Authorization") or not session:
                return self.answer(401 if session else 404, {"error": {}})
            if self.command == "DELETE":
                return self.answer(204)
            start, end, size = map(int, re.fullmatch(r"bytes (\d+)-(\d+)/(\d+)", self.headers["Content-Range"]).groups())
            if start != len(session["data"]) or end - start + 1 != len(self.body):
                return self.answer(416, {"error": {}})
            session["data"] += self.body
            if len(session["data"]) < size:
                assert len(self.body) % (320 * 1024) == 0
                return self.answer(202, {"nextExpectedRanges": [f"{end + 1}-"]})
            del Graph.sessions[path]
            item = session["item"]
            return self.store(session["path"], session["data"], item["fileSystemInfo"], item["@microsoft.graph.conflictBehavior"])
        if path.startswith("/content/"):
            assert not self.headers.get("Authorization")
            return self.content(Graph.items[path[9:]]["data"])
        if self.headers.get("Authorization", "")[7:] not in Graph.access:
            return self.answer(401, {"error": {}})
        if path == "/graph/me/drive":
            return self.answer(200, {"quota": {"total": 10000000000, "remaining": 9000000000, "used": 1000000000}})
        if path == "/graph/me":
            return self.answer(200, {"userPrincipalName": "user@example.com"})
        by_id = re.fullmatch(r"/graph/me/drive/items/([^/]+)(?:/(.*))?", path)
        by_path = re.fullmatch(r"/graph/me/drive/root(?::/(.*?)(?::/(.*))?|/(.*))?", path)
        if by_id:
            where, item, action = None, Graph.items.get(by_id[1]), by_id[2]
        else:
            where, action = by_path[1] or "", by_path[2] or by_path[3]
            item = self.walk(where)
        if action == "createUploadSession":
            name = f"/upload/{uuid.uuid4().hex}"
            Graph.sessions[name] = {"path": where, "data": b"", "item": json.loads(self.body)["item"]}
            return self.answer(200, {"uploadUrl": base + name})
        if action == "content" and self.command == "PUT":
            return self.store(where, self.body, None, query["@microsoft.graph.conflictBehavior"])
        if not item:
            return self.answer(404, {"error": {}})
        if action == "content":
            return self.answer(302, Location=f"{base.replace('127.0.0.1', 'localhost')}/content/{item['id']}")
        if action == "children" and self.command == "POST":
            body = json.loads(self.body)
            if self.child(item, body["name"]):
                return self.answer(409, {"error": {}})
            new = {"id": "01" + uuid.uuid4().hex.upper(), "name": body["name"], "folder": {}, "parent": item["id"], "fileSystemInfo": {"lastModifiedDateTime": stamp()}}
            Graph.items[new["id"]] = new
            return self.answer(201, self.show(new))
        if action == "children":
            all_items, start = self.inside(item), int(query.get("$skiptoken", 0))
            page = {"value": [self.show(child) for child in all_items[start:start + 2]]}
            if start + 2 < len(all_items):
                page["@odata.nextLink"] = f"{base}{address.path}?$skiptoken={start + 2}"
            return self.answer(200, page)
        if self.command == "DELETE":
            gone = [item]
            while gone:
                one = gone.pop()
                gone += self.inside(one)
                del Graph.items[one["id"]]
            return self.answer(204)
        if self.command == "PATCH":
            body = json.loads(self.body)
            above = body.pop("parentReference", {"id": item["parent"]})["id"]
            other = self.child(Graph.items[above], body.get("name", item["name"]))
            if other and other is not item:
                return self.answer(409, {"error": {}})
            item.update(body, parent=above)
        self.answer(200, self.show(item))


class Google(Base):
    """The part of Google Drive and its sign-in that the app uses. Its lists are a
    moment behind, names can be there twice, and only the ids are unique."""
    LATE = 0.4
    items = {
        "rootid": {"id": "rootid", "name": "My Drive", "mimeType": "application/vnd.google-apps.folder", "parents": [], "trashed": False},
        "team": {"id": "team", "name": "Team", "mimeType": "application/vnd.google-apps.folder", "parents": [], "trashed": False},
    }
    for number, (id, name, kind, above) in enumerate([
        ("odd", "odd", "application/vnd.google-apps.folder", "rootid"),
        ("doc", "A document", "application/vnd.google-apps.document", "odd"),
        ("link", "A link", "application/vnd.google-apps.shortcut", "odd"),
        ("first", "twice.txt", "text/plain", "odd"),
        ("second", "twice.txt", "text/plain", "odd"),
        ("slash", "one/two.txt", "text/plain", "odd"),
        ("only", "only", "application/vnd.google-apps.folder", "odd"),
        ("hidden", "Hidden", "application/vnd.google-apps.spreadsheet", "only"),
    ]):
        items[id] = {"id": id, "name": name, "mimeType": kind, "parents": [above], "trashed": False, "createdTime": f"2020-01-0{number + 1}T00:00:00Z", "modifiedTime": "2020-01-01T00:00:00Z"}
    # What lists say: earlier states with the time until which they are shown.
    old, data, sessions, codes, access, ids = {}, {}, {}, {}, set(), set()
    data.update(first=b"first", second=b"second", slash=b"slash")
    count = 0

    def refuse(self, status, reason):
        self.answer(status, {"error": {"code": status, "message": reason, "errors": [{"reason": reason}]}})

    def change(self, item, **new):
        Google.old.setdefault(item["id"], []).append((time.time() + self.LATE, dict(item) if item.get("name") else None))
        item.update(new)
        Google.items[item["id"]] = item

    def listed(self):
        for id, item in Google.items.items():
            earlier = [state for until, state in Google.old.get(id, []) if until > time.time()]
            shown = earlier[0] if earlier else item
            if shown:
                yield shown

    def trashed(self, item):
        while item:
            if item["trashed"]:
                return True
            item = Google.items.get(item["parents"][0]) if item["parents"] else None
        return False

    def show(self, item):
        view = {**item, "trashed": self.trashed(item)}
        if item["id"] in Google.data:
            view["size"] = str(len(Google.data[item["id"]]))
        return self.answer(200, view)

    def write(self, id, body, content):
        item = Google.items.get(id) if id else None
        if not item:
            if body["id"] in Google.items:
                return self.refuse(409, "fileIdInUse")
            assert body["id"] in Google.ids and Google.items[body["parents"][0]]
            item = {"id": body["id"], "trashed": False, "createdTime": stamp() + body["id"], "mimeType": "application/octet-stream"}
        Google.data[item["id"]] = content
        self.change(item, modifiedTime=stamp(), md5Checksum=hashlib.md5(content).hexdigest(), size=str(len(content)))
        item.update({key: body[key] for key in ("name", "parents", "modifiedTime") if key in body})
        return self.show(item)

    def handle_it(self):
        base = f"http://127.0.0.1:{self.server.server_port}"
        address = urllib.parse.urlsplit(self.path)
        query = dict(urllib.parse.parse_qsl(address.query))
        path = urllib.parse.unquote(address.path)
        if path == "/auth":
            assert query["code_challenge_method"] == "S256" and query["access_type"] == "offline" and query["client_id"] == "client"
            code = "4/" + uuid.uuid4().hex
            Google.codes[code] = (query["code_challenge"], query["redirect_uri"])
            return self.answer(302, Location=f"{query['redirect_uri']}/?" + urllib.parse.urlencode({"state": query["state"], "code": code, "scope": query["scope"]}))
        if path == "/token":
            form = dict(urllib.parse.parse_qsl(self.body.decode()))
            assert (form["client_id"], form["client_secret"]) == ("client", "secret")
            reply = {"access_token": uuid.uuid4().hex, "expires_in": 3600, "scope": "https://www.googleapis.com/auth/drive"}
            if form["grant_type"] == "authorization_code":
                proof = base64.urlsafe_b64encode(hashlib.sha256(form["code_verifier"].encode()).digest()).decode().rstrip("=")
                if (proof, form["redirect_uri"]) != Google.codes.pop(form["code"]):
                    return self.answer(400, {"error": "invalid_grant"})
                reply["refresh_token"] = "1//lasting"
            elif form["refresh_token"] != "1//lasting":
                return self.answer(400, {"error": "invalid_grant"})
            Google.access.add(reply["access_token"])
            return self.answer(200, reply)
        if path.startswith("/session/"):
            session = Google.sessions.get(path)
            if not session:
                return self.answer(404)
            if self.command == "DELETE":
                return self.answer(499)
            asked = re.fullmatch(r"bytes (?:(\d+)-(\d+)|\*)/(\d+)", self.headers["Content-Range"])
            if asked[1]:
                assert int(asked[1]) == len(session["data"]) and int(asked[2]) - int(asked[1]) + 1 == len(self.body)
                session["parts"] += 1
                # Half of the second part gets lost.
                if session["parts"] == 2:
                    session["data"] += self.body[:262144]
                    return self.answer(503)
                session["data"] += self.body
            if len(session["data"]) == int(asked[3]):
                return self.write(session["id"], session["body"], session["data"])
            assert len(session["data"]) % 262144 == 0
            if session["data"]:
                return self.answer(308, Range=f"bytes=0-{len(session['data']) - 1}")
            return self.answer(308)
        if self.headers.get("Authorization", "")[7:] not in Google.access:
            return self.refuse(401, "authError")
        Google.count += 1
        if Google.count % 61 == 0:
            return self.refuse(403, "userRateLimitExceeded")
        if path == "/drive/v3/about":
            return self.answer(200, {"user": {"emailAddress": "user@example.com"}, "storageQuota": {"limit": "10000000000", "usage": "1000000000"}})
        if path == "/drive/v3/drives":
            return self.answer(200, {"drives": [{"id": "team", "name": "Team"}]})
        if path == "/drive/v3/files/generateIds":
            new = [uuid.uuid4().hex for _ in range(int(query["count"]))]
            Google.ids.update(new)
            return self.answer(200, {"ids": new})
        assert query["supportsAllDrives"] == "true"
        upload = re.fullmatch(r"/upload/drive/v3/files(?:/(.+))?", path)
        if upload and query["uploadType"] == "resumable":
            name = f"/session/{uuid.uuid4().hex}"
            Google.sessions[name] = {"id": upload[1], "body": json.loads(self.body), "data": b"", "parts": 0}
            return self.answer(200, Location=base + name)
        if upload:
            line = re.fullmatch(r"multipart/related; boundary=(\w+)", self.headers["Content-Type"])[1].encode()
            first, second = self.body.removeprefix(b"--" + line).removesuffix(b"\r\n--" + line + b"--\r\n").split(b"\r\n--" + line + b"\r\n", 1)
            return self.write(upload[1], json.loads(first.split(b"\r\n\r\n", 1)[1]), second.split(b"\r\n\r\n", 1)[1])
        if path == "/drive/v3/files" and self.command == "POST":
            body = json.loads(self.body)
            if body["id"] in Google.items:
                return self.refuse(409, "fileIdInUse")
            assert body["id"] in Google.ids
            self.change({"id": body["id"]}, **body, trashed=False, createdTime=stamp() + body["id"], modifiedTime=stamp())
            return self.show(Google.items[body["id"]])
        if path == "/drive/v3/files":
            asked = re.fullmatch(r"'(\w+)' in parents and trashed=false(?: and name='(.*)')?", query["q"])
            wanted = asked[2] and re.sub(r"\\(.)", r"\1", asked[2])
            assert ("driveId" in query) == (asked[1] == "team" or self.within(asked[1], "team"))
            found = [item for item in self.listed() if asked[1] in item["parents"] and not self.trashed(item) and wanted in (None, item["name"])]
            start = int(query.get("pageToken") or 0)
            page = {"files": found[start:start + 3]}
            if start + 3 < len(found):
                page["nextPageToken"] = str(start + 3)
            return self.answer(200, page)
        item = Google.items.get({"root": "rootid"}.get(path.rpartition("/")[2], path.rpartition("/")[2]))
        if not item:
            return self.refuse(404, "notFound")
        if query.get("alt") == "media":
            if item["id"] not in Google.data:
                return self.refuse(403, "fileNotDownloadable")
            return self.content(Google.data[item["id"]])
        if self.command == "PATCH":
            body = json.loads(self.body)
            if "addParents" in query:
                assert item["parents"] == [query["removeParents"]] and Google.items[query["addParents"]]
                body["parents"] = [query["addParents"]]
            self.change(item, **{"modifiedTime": stamp(), **body})
        self.show(item)

    def within(self, id, above):
        while id:
            if id == above:
                return True
            id = next(iter(Google.items[id]["parents"]), None) if id in Google.items else None
        return False

def b64(data):
    return base64.urlsafe_b64encode(data).decode().rstrip("=")


def unb64(text):
    return base64.urlsafe_b64decode(text + "=" * (-len(text) % 4))


class Mega(Base):
    """The part of MEGA that the app uses. Like the real one it never sees a
    key or a name in the clear, except for those of the sign-in."""
    owner, salt, master = "USERHANDLE0", os.urandom(16), os.urandom(16)
    derived = hashlib.pbkdf2_hmac("sha512", b"secret", salt, 100_000, 32)
    rsa = RSA.generate(1024)
    sid = b"\x01" + os.urandom(42)
    sek, challenged = None, False
    files, uploads = {}, {}
    # What happened, for those who only ask for news.
    news = []
    nodes = {name: {"h": name, "p": "", "t": kind, "a": "", "ts": 1, "u": "USERHANDLE0"} for name, kind in (("ROOT", 2), ("INBOX", 3), ("TRASH", 4))}

    def login(self, sek, first):
        cls = Mega
        cls.sek = sek or cls.sek
        mpi = lambda n: n.bit_length().to_bytes(2, "big") + n.to_bytes((n.bit_length() + 7) // 8, "big")
        private = b"".join(map(mpi, (cls.rsa.p, cls.rsa.q, cls.rsa.d, cls.rsa.u)))
        private += bytes(-len(private) % 16)
        ecb = lambda key, data: AES.new(key, AES.MODE_ECB).encrypt(data)
        answer = {"ach": 0, "u": cls.owner, "sek": b64(cls.sek), "privk": b64(ecb(cls.master, private))}
        if first:
            plain = int.from_bytes(cls.sid + bytes(127 - len(cls.sid)), "big")
            answer |= {"k": b64(ecb(cls.derived[:16], cls.master)), "csid": b64(mpi(pow(plain, cls.rsa.e, cls.rsa.n)))}
        return answer

    def one(self, ask, sid):
        what = ask["a"]
        if what == "us0":
            return {"v": 2, "s": b64(self.salt)}
        if what == "us" and "user" in ask:
            if (ask["user"], ask["uh"]) != ("user@example.com", b64(self.derived[16:])):
                return -9
            if ask.get("mfa") != "123456":
                return -26
            return self.login(unb64(ask["sek"]), True)
        if sid != b64(self.sid):
            return -15
        if what == "us":
            return self.login(None, False)
        if what == "f":
            return {"f": list(self.nodes.values()), "sn": str(len(Mega.news))}
        if what == "uq":
            return {"mstrg": 10000000000, "cstrg": 1000000000, "cstrgn": {}}
        if what == "uga":
            return -9
        if what == "u":
            return {"p": f"http://127.0.0.1:{self.server.server_port}/up/{ask['s']}"}
        if what == "p":
            new, handle = ask["n"][0], uuid.uuid4().hex[:8]
            node = {"h": handle, "p": ask["t"], "t": new["t"], "a": new["a"], "k": f"{self.owner}:{new['k']}", "ts": int(time.time()), "u": self.owner}
            if new["t"] == 0:
                Mega.files[handle] = Mega.uploads.pop(new["h"])
                node["s"] = len(Mega.files[handle])
            self.nodes[handle] = node
            Mega.news.append({"a": "t", "ou": self.owner, "t": {"f": [dict(node)]}})
            return {"f": [node]}
        node = self.nodes.get(ask["n"])
        if not node:
            return -9
        if what == "m":
            node["p"] = ask["t"]
            moved = [node]
            for one in moved:
                moved += [other for other in self.nodes.values() if other["p"] == one["h"]]
            Mega.news.append({"a": "d", "n": node["h"], "ou": self.owner, "m": 1})
            Mega.news.append({"a": "t", "ou": self.owner, "t": {"f": [dict(one) for one in moved]}})
        elif what == "a":
            node["a"] = ask["attr"]
            Mega.news.append({"a": "u", "n": node["h"], "u": self.owner, "at": node["a"], "ts": 1})
        elif what == "g":
            return {"g": f"http://127.0.0.1:{self.server.server_port}/down/{ask['n']}", "s": node["s"], "at": node["a"]}
        else:
            return -2
        return 0

    def handle_it(self):
        address = urllib.parse.urlsplit(self.path)
        if address.path.startswith("/up/"):
            assert len(self.body) == int(address.path.split("/")[2])
            handle = uuid.uuid4().hex
            Mega.uploads[handle] = self.body
            return self.answer(200, handle.encode(), "text/plain")
        if address.path.startswith("/down/"):
            parts = address.path.split("/")
            start, _, end = parts[3].partition("-") if len(parts) > 3 else ("0", "", "")
            data = self.files[parts[2]]
            return self.answer(200, data[int(start):int(end or len(data)) + 1], "application/octet-stream")
        if address.path == "/sc":
            since = int(dict(urllib.parse.parse_qsl(address.query))["sn"])
            if since == len(Mega.news):
                return self.answer(200, {"w": "http://127.0.0.1/wait"})
            return self.answer(200, {"a": Mega.news[since:], "sn": str(len(Mega.news))})
        asks = json.loads(self.body)
        if asks[0]["a"] == "us0" and not Mega.challenged:
            answer = self.headers.get("X-Hashcash")
            token = b64(b"t" * 48)
            if not answer:
                return self.answer(402, X_Hashcash=f"1:180:1700000000:{token}")
            version, back, prefix = answer.split(":")
            value = hashlib.sha256(unb64(prefix) + b"t" * 48 * 262144).digest()[:4]
            assert (version, back) == ("1", token) and int.from_bytes(value, "big") <= (((180 & 63) << 1) + 1) << ((180 >> 6) * 7 + 3)
            Mega.challenged = True
        sid = dict(urllib.parse.parse_qsl(address.query)).get("sid")
        self.answer(200, [self.one(ask, sid) for ask in asks])

def serve(handler):
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{server.server_port}"


for folder in ("webdav", "nextcloud/files", "nextcloud/uploads"):
    (root / folder).mkdir(parents=True)
dav = wsgi.Server(("127.0.0.1", 0), WsgiDAVApp({
    "provider_mapping": {"/dav": str(root / "webdav")}, "verbose": 0, "logging": {"enable": False},
    "http_authenticator": {"accept_basic": True, "accept_digest": False, "default_to_digest": False},
    "simple_dc": {"user_mapping": {"*": {"user": {"password": "secret"}}}},
}))
dav.prepare()
threading.Thread(target=dav.serve, daemon=True).start()
graph = serve(Graph)
google = serve(Google)
environment = {
    "TEST_FOLDER": str(root),
    "TEST_WEBDAV": f"http://127.0.0.1:{dav.bind_addr[1]}/dav",
    "TEST_NEXTCLOUD": serve(Nextcloud),
    "LTF_GRAPH_URL": graph + "/graph",
    "LTF_LOGIN_URL": graph,
    "LTF_GOOGLE_API": google,
    "LTF_GOOGLE_LOGIN": google + "/auth",
    "LTF_GOOGLE_TOKEN": google + "/token",
    "LTF_GOOGLE_CLIENT": "client",
    "LTF_GOOGLE_SECRET": "secret",
    "LTF_MEGA_URL": serve(Mega) + "/",
}
try:
    code = subprocess.run(sys.argv[1:], env={**os.environ, **environment}).returncode
finally:
    shutil.rmtree(root, ignore_errors=True)
# The threads of the servers would keep it alive.
sys.stdout.flush()
os._exit(code)