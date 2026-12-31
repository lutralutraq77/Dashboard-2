# Runs inside a box, never outside. It reads one request on each line and answers each with one line,
# both in JSON. What it does stays inside the box, so nothing in the project can reach the server
# through it. It uses only what comes with Python.
import base64, json, os, shutil, stat, subprocess, sys, tempfile

ROOT = os.path.realpath(os.getcwd())
LIST, TEXT, PICTURE, DIFF, FILES = 2000, 700_000, 5_000_000, 600_000, 3000
PIECE = 3_000_000
EMPTY = "4b825dc642cb6eb9a060e54bf8d69288fbee4904"
PICTURES = {".png": "png", ".jpg": "jpeg", ".jpeg": "jpeg", ".gif": "gif", ".webp": "webp"}
DESK = tempfile.mkdtemp(prefix="desk-")
os.umask(0o022)


class No(Exception):
    def __init__(self, text, code=None):
        super().__init__(text)
        self.code = code


def place(path, there=True, last=True):
    """Where a path of the project is. Nothing outside the project, and nothing of git's own."""
    if not isinstance(path, str) or "\0" in path or path.startswith("/"):
        raise No("That is not a path in the project.")
    parts = [part for part in path.split("/") if part not in ("", ".")]
    if ".." in parts or ".git" in parts:
        raise No("That is not a path in the project.")
    full = os.path.join(ROOT, *parts)
    # The thing itself for deleting, and what a link leads to for all the rest
    real = os.path.realpath(full) if last else os.path.join(os.path.realpath(os.path.dirname(full)), os.path.basename(full))
    inside = os.path.relpath(real, ROOT).split("/")
    if inside[0] == ".." or ".git" in inside:
        raise No("This leads out of the project, so it is not opened here.", "outside")
    if there and not os.path.lexists(real):
        raise No("It is not there any more.", "gone")
    return real


def stamp(data):
    return "%d-%d" % (data.st_mtime_ns, data.st_size)


def plain(path):
    data = os.stat(path)
    if not stat.S_ISREG(data.st_mode):
        raise No("This is not a file.")
    return data


def readable(name):
    try:
        name.encode()
        return True
    except UnicodeEncodeError:
        return False


def do_list(ask):
    folder = place(ask.get("path", ""))
    if not os.path.isdir(folder):
        raise No("This is not a folder.")
    found = []
    odd = 0
    with os.scandir(folder) as entries:
        for entry in entries:
            if entry.name == ".git":
                continue
            if not readable(entry.name):
                odd += 1
                continue
            try:
                is_dir = entry.is_dir()
                size = 0 if is_dir else entry.stat().st_size
            except OSError:
                is_dir, size = False, 0
            found.append({"name": entry.name, "dir": is_dir, "link": entry.is_symlink(), "size": size})
    found.sort(key=lambda one: (not one["dir"], one["name"].lower(), one["name"]))
    return {"entries": found[:LIST], "more": max(0, len(found) - LIST), "odd": odd}


def do_read(ask):
    path = place(ask["path"])
    data = plain(path)
    answer = {"size": data.st_size, "stamp": stamp(data)}
    kind = PICTURES.get(os.path.splitext(path)[1].lower())
    if kind and data.st_size <= PICTURE:
        with open(path, "rb") as file:
            return {**answer, "kind": "picture", "type": "image/" + kind, "data": base64.b64encode(file.read()).decode()}
    if data.st_size > TEXT:
        return {**answer, "kind": "big"}
    with open(path, "rb") as file:
        raw = file.read()
    try:
        text = raw.decode()
        if "\0" in text:
            raise ValueError
        return {**answer, "kind": "text", "text": text}
    except ValueError:
        return {**answer, "kind": "other"}


def do_piece(ask):
    path = place(ask["path"])
    data = plain(path)
    with open(path, "rb") as file:
        file.seek(ask["at"])
        raw = file.read(PIECE)
    return {"size": data.st_size, "stamp": stamp(data), "data": base64.b64encode(raw).decode()}


def put_there(path, source):
    """Moves a finished file into its place in one step, with the rights that the old one had."""
    if os.path.exists(path):
        shutil.copymode(path, source)
    else:
        os.chmod(source, 0o644)
    os.replace(source, path)


def beside(path):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    return tempfile.mkstemp(prefix=".ai-box-", dir=os.path.dirname(path))


def do_write(ask):
    path = place(ask["path"], there=False)
    if path == ROOT or os.path.isdir(path):
        raise No("There is a folder with this name.")
    old = ask.get("stamp")
    if old is None and os.path.lexists(path):
        raise No("There is a file with this name already.", "there")
    if old is not None and (not os.path.exists(path) or stamp(plain(path)) != old):
        raise No("This file was changed since you opened it.", "changed")
    handle, new = beside(path)
    try:
        with os.fdopen(handle, "wb") as file:
            file.write(ask["text"].encode())
        put_there(path, new)
    except BaseException:
        if os.path.exists(new):
            os.unlink(new)
        raise
    return {"stamp": stamp(os.stat(path))}


def upload(item):
    if not isinstance(item, str) or not item.isalnum() or len(item) > 64:
        raise No("That is not an upload.")
    return os.path.join(DESK, item)


def do_part(ask):
    """One part of a file that a person adds. It waits outside the project until it is whole."""
    path = upload(ask["item"])
    size = os.path.getsize(path) if os.path.exists(path) else 0
    if ask["at"] != size:
        raise No("A part of the file is missing. Try again.")
    with open(path, "ab") as file:
        file.write(base64.b64decode(ask["data"], validate=True))
        return {"size": file.tell()}


def do_put(ask):
    source = upload(ask["item"])
    if not os.path.exists(source):
        open(source, "wb").close()
    path = place(ask["path"], there=False)
    if path == ROOT or os.path.isdir(path):
        raise No("There is a folder with this name.")
    if os.path.lexists(path) and not ask.get("over"):
        raise No("There is a file with this name already.", "there")
    handle, new = beside(path)
    os.close(handle)
    try:
        shutil.copyfile(source, new)
        put_there(path, new)
    except BaseException:
        if os.path.exists(new):
            os.unlink(new)
        raise
    os.unlink(source)
    return {}


def do_folder(ask):
    path = place(ask["path"], there=False)
    if os.path.lexists(path):
        raise No("There is something with this name already.", "there")
    os.makedirs(path)
    return {}


def do_remove(ask):
    path = place(ask["path"], last=False)
    if path == ROOT:
        raise No("The project itself is not deleted here.")
    if os.path.isdir(path) and not os.path.islink(path):
        shutil.rmtree(path)
    else:
        os.unlink(path)
    return {}


def git(*args, given=None, good=(0,), env=None):
    """Runs git. No program that the project names, except what git itself needs."""
    words = ["git", "-c", "core.quotepath=off", "-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null", "-c", "commit.gpgsign=false", *args]
    more = {"GIT_LITERAL_PATHSPECS": "1", "GIT_TERMINAL_PROMPT": "0", "LC_ALL": "C.UTF-8", **(env or {})}
    done = subprocess.run(words, input=given, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env={**os.environ, **more})
    if done.returncode not in good:
        lines = done.stderr.decode(errors="replace").strip().splitlines() or ["git stopped without a word."]
        raise No("git: " + lines[0].removeprefix("fatal: ").removeprefix("error: "), "git")
    return done.stdout


def ref(name):
    done = subprocess.run(["git", "rev-parse", "--verify", "--quiet", name + "^{commit}"], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    return done.stdout.decode().strip() or None


def has_git():
    return os.path.lexists(os.path.join(ROOT, ".git"))


def branch():
    done = subprocess.run(["git", "symbolic-ref", "--quiet", "--short", "HEAD"], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    return done.stdout.decode(errors="replace").strip() or None


def is_joined(path):
    """Whether a file that both sides changed is text without git's marks around the two sides."""
    try:
        with open(place(path, last=False), "rb") as file:
            text = file.read()
    except (No, OSError):
        return False
    return b"\0" not in text and not any(line.startswith((b"<<<<<<< ", b">>>>>>> ")) for line in text.splitlines())


def changed(hidden):
    """Every file that is not as in the last commit. Hidden files look empty here, so they are left out."""
    parts = git("status", "--porcelain=v2", "-z", "--untracked-files=all").split(b"\0")
    files = []
    hidden = set(hidden)
    at = 0
    while at < len(parts):
        part = parts[at].decode(errors="surrogateescape")
        at += 1
        if part[:1] == "1":
            fields = part.split(" ", 8)
            path, old, marks = fields[8], None, fields[1]
            state = "gone" if "D" in marks else "new" if "A" in marks else "changed"
        elif part[:1] == "2":
            fields = part.split(" ", 9)
            path, state = fields[9], "moved"
            old = parts[at].decode(errors="surrogateescape")
            at += 1
        elif part[:1] == "u":
            path, old = part.split(" ", 10)[10], None
            # Someone may have joined the two sides in the file, which git only hears of when it is added
            state = "changed" if part[2:4] in ("UU", "AA") and is_joined(path) else "clash"
        elif part[:1] == "?":
            path, old, state = part[2:], None, "new"
        else:
            continue
        # A folder is a repository of its own, which this one does not hold
        if path.endswith("/") or path in hidden or old in hidden or not readable(path) or not readable(old or ""):
            continue
        files.append({"path": path, "old": old, "state": state})
    return files


def counts(files, base):
    """How many lines each file gained and lost. Files that git does not know yet are counted here."""
    known = {}
    parts = git("diff", "--numstat", "-z", "--no-ext-diff", "--no-textconv", "--no-renames", base).split(b"\0")
    for part in parts:
        fields = part.decode(errors="surrogateescape").split("\t", 2)
        if len(fields) == 3 and fields[0] != "-":
            known[fields[2]] = (int(fields[0]), int(fields[1]))
    for one in files:
        if one["path"] in known:
            more, less = known[one["path"]]
            gone = known.get(one["old"], (0, 0))[1] if one["old"] else 0
            one["more"], one["less"] = more, less
            if one["old"]:
                one["more"], one["less"] = max(0, more - gone), max(0, gone - more)
        elif one["state"] == "new":
            path = os.path.join(ROOT, one["path"])
            if os.path.isfile(path) and not os.path.islink(path) and os.path.getsize(path) <= TEXT:
                with open(path, "rb") as file:
                    raw = file.read()
                if b"\0" not in raw:
                    one["more"], one["less"] = raw.count(b"\n") + (raw[-1:] not in (b"", b"\n")), 0


def do_changes(ask):
    if not has_git():
        return {"git": False}
    head = ref("HEAD")
    files = changed(ask["hidden"])
    shown = files[:FILES]
    counts(shown, head or EMPTY)
    log = []
    if head:
        for line in git("log", "-n", "30", "--format=%h%x1f%an%x1f%ct%x1f%s").decode(errors="replace").split("\n"):
            if not line:
                continue
            short, who, when, text = line.split("\x1f", 3)
            log.append({"id": short, "by": who[:100], "at": int(when), "text": text[:300]})
    merging = os.path.exists(os.path.join(git("rev-parse", "--absolute-git-dir").decode().strip(), "MERGE_HEAD"))
    return {"git": True, "branch": branch(), "head": head, "files": shown, "more": len(files) - len(shown),
            "log": log, "merging": merging}


def find(ask):
    for one in changed(ask["hidden"]):
        if one["path"] == ask["path"]:
            return one
    raise No("This file has no changes any more.", "gone")


def do_diff(ask):
    one = find(ask)
    head = ref("HEAD") or EMPTY
    words = ["--no-color", "--no-ext-diff", "--no-textconv"]
    known = git("ls-files", "-z", "--", one["path"]) or one["state"] in ("gone", "moved")
    if known:
        paths = [path for path in (one["old"], one["path"]) if path]
        raw = git("diff", *words, "-M", head, "--", *paths)
    else:
        raw = git("diff", *words, "--no-index", "--", "/dev/null", one["path"], good=(0, 1))
    text = raw[:DIFF].decode(errors="replace")
    return {**one, "diff": text, "cut": len(raw) > DIFF}


def do_back(ask):
    """Puts one file back to how it is in the last commit. A file that is new since then goes."""
    one = find(ask)
    head = ref("HEAD")
    paths = [path for path in (one["old"], one["path"]) if path]
    for path in paths:
        place(path, there=False, last=False)
        in_head = head and git("ls-tree", "-z", "HEAD", "--", path)
        if in_head:
            git("restore", "--source=HEAD", "--staged", "--worktree", "--", path)
        else:
            git("rm", "--cached", "--quiet", "--force", "--ignore-unmatch", "--", path)
            full = os.path.join(ROOT, path)
            if os.path.lexists(full):
                os.unlink(full)
    return {}


def do_commit(ask):
    """Commits the files that were picked, as the person. Files with secrets never go in."""
    files = {one["path"]: one for one in changed(ask["hidden"])}
    picked = [files[path] for path in ask["paths"] if path in files]
    if not picked:
        raise No("There is nothing to commit.", "gone")
    if any(one["state"] == "clash" for one in picked):
        raise No("Claude has to finish the merge first: some files hold both sides.", "clash")
    paths = [path for one in picked for path in (one["old"], one["path"]) if path]
    given = "\0".join(paths).encode(errors="surrogateescape")
    from_here = ["--pathspec-from-file=-", "--pathspec-file-nul"]
    # What is gone from both places needs no adding, and git would not find it
    there = [path for path in paths if os.path.lexists(os.path.join(ROOT, path)) or git("ls-files", "-z", "--", path)]
    if there:
        git("add", "--all", *from_here, given="\0".join(there).encode(errors="surrogateescape"))
    env = {}
    for who in ("AUTHOR", "COMMITTER"):
        env["GIT_%s_NAME" % who], env["GIT_%s_EMAIL" % who] = ask["name"], ask["email"]
    words = ["commit", "--quiet", "--no-verify", "-m", ask["text"]]
    folder = git("rev-parse", "--absolute-git-dir").decode().strip()
    if os.path.exists(os.path.join(folder, "MERGE_HEAD")):
        # Here git takes all that is staged, so that has to be what the person sees and picked
        staged = set(git("diff", "--cached", "--name-only", "-z", "--no-renames").decode(errors="surrogateescape").split("\0"))
        for path in staged & set(ask["hidden"]):
            sides = [git("rev-parse", "--verify", "--quiet", side + path, good=(0, 1, 128)) for side in (":", "HEAD:", "MERGE_HEAD:")]
            if sides[0] not in sides[1:]:
                git("restore", "--staged", "--source=HEAD", "--", path)
        others = [one for one in list(files.values())[:FILES] if one not in picked]
        for one in others:
            if one["state"] == "clash" or staged & {one["path"], one["old"]}:
                raise No("Two sides are being joined, so all of it goes into one commit. Pick %s as well." % one["path"], "joining")
        git(*words, env=env)
    else:
        git(*words, *from_here, given=given, env=env)
    return {"head": ref("HEAD")}


def do_where(ask):
    """What has to be known before commits are sent or fetched."""
    if not has_git():
        return {"git": False}
    done = subprocess.run(["git", "config", "--get", "remote.origin.url"], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    return {"git": True, "branch": branch(), "head": ref("HEAD"), "origin": done.stdout.decode(errors="replace").strip()}


def do_pack(ask):
    """Puts commits into one file, without those that the other side has."""
    path = upload("pack")
    known = [one for one in ask["known"] if ref(one)]
    tip = ref("HEAD")
    if tip is None:
        raise No("There is no commit yet.", "empty")
    if any(subprocess.run(["git", "merge-base", "--is-ancestor", tip, one]).returncode == 0 for one in known):
        return {"head": tip, "size": 0}
    git("bundle", "create", "--quiet", path, "HEAD", "--not", *known)
    return {"head": tip, "size": os.path.getsize(path)}


def do_packed(ask):
    with open(upload("pack"), "rb") as file:
        file.seek(ask["at"])
        return {"data": base64.b64encode(file.read(PIECE)).decode()}


def do_take(ask):
    """Takes in commits that came from the other side, but only when nothing has to be merged."""
    path = upload(ask["item"])
    theirs = "refs/remotes/origin/" + ask["branch"]
    if os.path.exists(path):
        try:
            git("fetch", "--quiet", "--no-tags", "--no-write-fetch-head", path, "+refs/box/in:" + theirs)
        finally:
            os.unlink(path)
    tip = ref(theirs)
    if tip is None:
        raise No("The commits did not arrive.")
    head = ref("HEAD")
    if head is None and not ask.get("first"):
        raise No("This project has no commit yet.", "empty")
    if head is None:
        git("reset", "--quiet", "--hard", tip)
        return {"state": "new", "head": tip}
    is_in = lambda a, b: subprocess.run(["git", "merge-base", "--is-ancestor", a, b]).returncode == 0
    if is_in(tip, head):
        return {"state": "same", "head": head}
    if not is_in(head, tip):
        return {"state": "both", "head": head}
    git("merge", "--quiet", "--ff-only", tip)
    return {"state": "new", "head": tip}


def do_sent(ask):
    """The other side has these commits now."""
    git("update-ref", "refs/remotes/origin/" + ask["branch"], ask["head"])
    return {}


for line in sys.stdin:
    try:
        ask = json.loads(line)
        answer = {"ok": globals()["do_" + ask["do"]](ask)}
    except No as no:
        answer = {"error": str(no), "code": no.code}
    except OSError as error:
        answer = {"error": "%s." % (error.strerror or "It did not work"), "code": "system"}
    except Exception as error:
        answer = {"error": "This did not work: %s." % type(error).__name__, "code": "broken"}
    sys.stdout.write(json.dumps(answer) + "\n")
    sys.stdout.flush()
