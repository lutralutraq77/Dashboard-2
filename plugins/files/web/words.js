// Places, sizes, times and kinds in words, and other things that need no page. `node --test`
// checks it.
//
// A place is written "server:/path", and ":/path" on this server. A name on the server can hold
// bytes that are no letters. They arrive as letters from a part of Unicode that nobody uses, so
// that they find the same file again, and people see � for them.

export const split = (at) => {
  const n = at.indexOf(":");
  return [at.slice(0, n), at.slice(n + 1)];
};
export const serverOf = (at) => split(at)[0];
export const pathOf = (at) => split(at)[1];
export const nameOf = (at) => pathOf(at).split("/").pop() || "/";
export const join = (at, name) => (at.endsWith("/") ? at + name : `${at}/${name}`);
export function parent(at) {
  const [server, path] = split(at);
  return `${server}:${path.slice(0, path.lastIndexOf("/")) || "/"}`;
}
export const isIn = (at, folder) => at === folder || at.startsWith(folder.endsWith("/") ? folder : `${folder}/`);

/** Text from a file name, for people. */
export const shown = (text) => text.replace(/[\u{10FE00}-\u{10FEFF}\p{Cc}]/gu, "\uFFFD");

/** The steps to a place: [label, place]. `home` is the home folder there, and `own` the name of this server. */
export function steps(at, home, own) {
  const [server, path] = split(at);
  const atHome = isIn(path, home);
  const first = atHome ? home : "/";
  let to = `${server}:${first}`;
  const all = [[atHome ? (server ? `${server} Home` : "Home") : server || own, to]];
  for (const part of path.slice(first.length).split("/").filter(Boolean)) all.push([shown(part), (to = join(to, part))]);
  return all;
}

export function size(n) {
  if (n < 1000) return `${n} B`;
  let at = 0;
  let x = n;
  while (x >= 1000 && at < 4) {
    x /= 1000;
    at++;
  }
  return `${x < 9.95 ? x.toFixed(1) : Math.round(x)} ${["B", "KB", "MB", "GB", "TB"][at]}`;
}

const day = (time) => new Date(time).setHours(0, 0, 0, 0);
export function when(time, now = Date.now()) {
  const minutes = (now - time) / 6e4;
  if (minutes >= 0 && minutes < 1) return "just now";
  if (minutes >= 0 && minutes < 60) return `${Math.floor(minutes)} min ago`;
  const date = new Date(time);
  const clock = date.toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
  const days = Math.round((day(now) - day(time)) / 864e5);
  if (days === 0) return `today ${clock}`;
  if (days === 1) return `yesterday ${clock}`;
  return date.toLocaleDateString("en-GB", { day: "numeric", month: "short", year: "numeric" });
}

const group = (picture, words, ends) => ends.split(" ").map((end) => [end, [picture, words]]);
const KINDS = Object.fromEntries([
  ...group("image", "Photo", "jpg jpeg heic"), ...group("image", "Picture", "png gif webp avif bmp svg ico tif tiff"),
  ...group("film", "Video", "mkv mp4 mov avi webm m4v"), ...group("music", "Music", "flac mp3 ogg opus m4a wav aac"),
  ...group("file", "PDF", "pdf"), ...group("box", "Archive", "zip zst gz xz bz2 tar tgz 7z rar"), ...group("disk", "Disk image", "iso img qcow2"),
  ...group("log", "Text", "md txt"), ...group("log", "Log", "log"), ...group("code", "Script", "sh bash py js ts rs c h cpp go rb pl css html"),
  ...group("code", "Settings", "yaml yml conf json toml ini service xml"), ...group("grid", "Spreadsheet", "xlsx ods csv"),
]);
/** Kinds that are text as good as always, as long as nobody has looked inside. */
const TEXT = ["Text", "Log", "Script", "Settings"];

export const isFolder = (kind) => kind === "d" || kind === "D";
/** The picture and the words for a file. `isText` is known once the file was looked at. */
export function kindOf(name, kind, isText = false) {
  const own = { d: ["share", "Folder"], D: ["link", "Link to a folder"], F: ["link", "Link to a file"], x: ["link", "Link that leads nowhere"], o: ["file", "Not a normal file"] }[kind];
  const end = name.includes(".", 1) ? name.split(".").pop().toLowerCase() : "";
  return own ?? (Object.hasOwn(KINDS, end) ? KINDS[end] : isText ? ["log", "Text"] : ["file", "File"]);
}
export const looksLikeText = (name) => TEXT.includes(kindOf(name, "f")[1]);

/** One item, or how many. */
export const count = (names) => (names.length === 1 ? shown(names[0]) : `${names.length} items`);

const letters = new Intl.Collator("en", { numeric: true });
/** Rows in the order a person chose: `by` name, size, when or who, `way` 1 or -1. Folders come first. */
export function inOrder(rows, [by, way], mixed = false) {
  const key = { size: (row) => (isFolder(row.kind) ? -1 : row.size), when: (row) => row.time, who: (row) => row.owner }[by];
  const first = (row) => (mixed || !isFolder(row.kind) ? 1 : 0);
  return rows.sort((a, b) => first(a) - first(b) || (key && way * (key(a) < key(b) ? -1 : key(a) > key(b) ? 1 : 0)) || (by === "name" ? way : 1) * letters.compare(a.name, b.name));
}

/** The rows that can be seen, and some around them: [from, to]. A short list is drawn whole. */
export function inSight(count, height, top, room, spare = 30) {
  if (count <= 400) return [0, count];
  const from = Math.max(0, Math.min(count, Math.floor(top / height)) - spare);
  // In steps, so that a small move draws nothing anew
  const start = from - (from % spare);
  return [start, Math.min(count, start + Math.ceil(room / height) + 3 * spare)];
}

/** Most steps that comparing may take. Two long texts with little in common would take minutes. */
const WORK = 4e6;
/** The lines that differ, as [sign, text]. */
export function differ(before, now) {
  const a = before.split("\n"), b = now.split("\n");
  let top = 0, end = 0;
  while (top < a.length && top < b.length && a[top] === b[top]) top++;
  while (end < a.length - top && end < b.length - top && a.at(-1 - end) === b.at(-1 - end)) end++;
  const x = a.slice(top, a.length - end), y = b.slice(top, b.length - end);
  const same = (lines) => lines.map((line) => [" ", line]);
  const [first, last] = [same(a.slice(0, top)), same(a.slice(a.length - end))];
  if (x.length * y.length > WORK) return [...first, ...x.map((line) => ["-", line]), ...y.map((line) => ["+", line]), ...last];
  const wide = y.length + 1;
  const long = new Uint32Array((x.length + 1) * wide);
  for (let i = x.length - 1; i >= 0; i--) for (let j = y.length - 1; j >= 0; j--) long[i * wide + j] = x[i] === y[j] ? long[(i + 1) * wide + j + 1] + 1 : Math.max(long[(i + 1) * wide + j], long[i * wide + j + 1]);
  const out = [];
  let i = 0, j = 0;
  while (i < x.length || j < y.length) {
    if (i < x.length && j < y.length && x[i] === y[j]) {
      out.push([" ", x[i++]]);
      j++;
    } else if (i < x.length && (j >= y.length || long[(i + 1) * wide + j] >= long[i * wide + j + 1])) out.push(["-", x[i++]]);
    else out.push(["+", y[j++]]);
  }
  return [...first, ...out, ...last];
}

/** Rights as numbers. `parts` are what the owner, the group and the others may do (0 to 7), and only the ones in `changed` get new rights. */
export function rightsOf(before, parts, changed, isDir, run) {
  return parts.reduce((sum, part, n) => {
    const shift = 6 - 3 * n;
    const old = (before >> shift) & 7;
    const may = part & 6;
    const bits = changed.has(n) ? may | (isDir ? may && 1 : run && may ? 1 : 0) : old;
    return sum | (bits << shift);
  }, 0);
}

/** A line as an agent types it: its words, and settings such as why="…". */
export function readCommand(line) {
  const words = [], settings = {};
  for (const [text] of line.trim().matchAll(/(?:"[^"]*"|[^\s"])+/g)) {
    const [, name, value] = text.match(/^([a-z]+)=(.*)$/s) ?? [];
    if (name) settings[name] = value.replaceAll('"', "");
    else words.push(text.replaceAll('"', ""));
  }
  if (words[0] === "files") words.shift();
  return { words, settings, body: "" };
}

/** Bytes of a file in one request, which has room for a million letters. */
export const PART = 600_000;
export function toBase64(bytes) {
  let text = "";
  for (let at = 0; at < bytes.length; at += 8192) text += String.fromCharCode(...bytes.subarray(at, at + 8192));
  return btoa(text);
}
export const fromBase64 = (text) => Uint8Array.from(atob(text), (letter) => letter.charCodeAt(0));

/** Sends one file with `ask`, which hands a request to the program. `told(sent)` hears how much is there. Gives the answer to the last request. */
export async function sendFile(ask, to, file, told = () => {}) {
  const { upload } = await ask({ do: "upload", to, name: file.name, size: file.size });
  try {
    for (let at = 0; at < file.size; at += PART) {
      const part = new Uint8Array(await file.slice(at, at + PART).arrayBuffer());
      await ask({ do: "move-part", id: upload, at, data: toBase64(part) });
      told(at + part.length);
    }
    return await ask({ do: "uploaded", id: upload });
  } catch (error) {
    ask({ do: "stop-upload", id: upload }).catch(() => {});
    throw error;
  }
}

/** The place that someone typed, such as `~/Films`, or `nas: /tank` on a linked server. */
export function placeOf(text, servers) {
  const [, name, rest] = /^([\w-]+):\s*(.*)$/s.exec(text.trim()) ?? [];
  const [id, path] = name && servers.includes(name) ? [name, rest] : ["", text.trim()];
  return `${id}:${path.replace(/(.)\/+$/, "$1") || "/"}`;
}
