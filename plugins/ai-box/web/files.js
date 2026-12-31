// The files that go with a message. They stay in the page until the message is sent, and then go
// to the program in parts, which hands them to Claude inside the message. No page elements here, so `node --test` can check it.

/** The same numbers are in src/settings.rs. */
export const MOST = 10;
const LARGEST = 10 * 1024 * 1024;
/** Bytes in one request, which has room for a million letters. */
export const PART = 400_000;

const HEX = Array.from({ length: 256 }, (_, n) => n.toString(16).padStart(2, "0"));
export const hex = (bytes) => Array.from(bytes, (byte) => HEX[byte]).join("");

/** Adds files to the ones that are there. Gives the new list, and why some were left out. */
export function join(list, files) {
  const large = files.filter((file) => file.size > LARGEST).map((file) => file.name);
  const fit = files.filter((file) => file.size <= LARGEST);
  const room = Math.max(0, MOST - list.length);
  const says = [large.length > 0 && `${large.join(", ")} is larger than 10 MB, so it was left out.`, fit.length > room && `A message can have ${MOST} files at most.`];
  return { list: [...list, ...fit.slice(0, room)], says: says.filter(Boolean).join(" ") };
}

/** Sends one file with `ask`, which hands a request to the program. Gives its name there. */
export async function upload(ask, file) {
  let item;
  let at = 0;
  do {
    const part = new Uint8Array(await file.slice(at, at + PART).arrayBuffer());
    const which = item ? { item, at } : { name: file.name };
    const answer = await ask({ do: "attach", ...which, data: hex(part) });
    item ??= answer.file;
    at += part.length;
  } while (at < file.size);
  return item;
}

/** Sends all of them. When one fails, none stays there. */
export async function uploadAll(ask, files) {
  const sent = [];
  try {
    for (const file of files) sent.push(await upload(ask, file));
  } catch (error) {
    dropAll(ask, sent);
    throw error;
  }
  return sent;
}

/** Takes back files whose message was not sent. What cannot be deleted now goes after a day. */
export const dropAll = (ask, ids) => ids.forEach((item) => ask({ do: "detach", item }).catch(() => {}));

/** Longest side of a picture that Claude looks at in full. */
const SIDE = 2000;
/** From this many bytes a picture is worth making smaller. */
const LIGHT = 1_500_000;

/** The size that a picture is made smaller to, or null when it can stay as it is. */
export function smaller({ width, height }, bytes) {
  const by = Math.min(1, SIDE / Math.max(width, height));
  if (by === 1 && bytes <= LIGHT) return null;
  return { width: Math.max(1, Math.round(width * by)), height: Math.max(1, Math.round(height * by)) };
}

// Files of the project itself

/** Bytes in one request, which has room for a million letters. src/desk.py gives out more at once. */
const PIECE = 600_000;
/** What a person can add to a project from the page. */
export const LARGEST_ADDED = 200 * 1024 * 1024;

export function letters(bytes) {
  let text = "";
  // All at once would be too many arguments
  for (let at = 0; at < bytes.length; at += 8192) text += String.fromCharCode(...bytes.subarray(at, at + 8192));
  return btoa(text);
}
export const bytesOf = (text) => Uint8Array.from(atob(text), (letter) => letter.charCodeAt(0));

/** Puts a file into the project, part by part. `says(share)` hears how far it is, from 0 to 1. */
export async function putIn(ask, id, path, file, over, says = () => {}) {
  const item = hex(crypto.getRandomValues(new Uint8Array(12)));
  for (let at = 0; at < file.size; at += PIECE) {
    const part = new Uint8Array(await file.slice(at, at + PIECE).arrayBuffer());
    await ask({ do: "part", id, item, at, data: letters(part) });
    says(Math.min(1, (at + part.length) / file.size));
  }
  return ask({ do: "put", id, item, path, over });
}

/** Brings a file out of the project. */
export async function takeOut(ask, id, path, says = () => {}) {
  const parts = [];
  let at = 0;
  let first = null;
  do {
    const piece = await ask({ get: "piece", id, path, at });
    first ??= piece;
    if (piece.stamp !== first.stamp) throw new Error("The file was changed meanwhile. Try again.");
    const part = bytesOf(piece.data);
    if (!part.length) break;
    parts.push(part);
    at += part.length;
    says(at / first.size);
  } while (at < first.size);
  return new Blob(parts);
}

const ENDS = /(\r\n|\r|\n)/;
/**
 * A field in the page only knows one kind of line end. This gives the file its own back: each line that
 * is still there keeps its end, and new lines get the one that the line before them had.
 */
export function asBefore(text, old) {
  if (!old.includes("\r")) return text;
  // Lines and their ends take turns
  const [now, was] = [text, old].map((all) => all.split(ENDS));
  const [n, m] = [now.length, was.length];
  let from = 0;
  while (from < n && from < m && now[from] === was[from]) from += 2;
  let back = 0;
  while (back + from < Math.min(n, m) && now[n - 1 - back] === was[m - 1 - back]) back += 2;
  const usual = was[1];
  for (let at = 1; at < n; at += 2) {
    // The end behind the last lines belongs to the line before it
    if (at < from) now[at] = was[at];
    else if (at > n - 1 - back) now[at] = was[at + m - n];
    else now[at] = was[Math.min(at, m - 2)] ?? usual;
  }
  return now.join("");
}
/** Whether what is in the field differs from the file. */
export const isOther = (typed, old) => asBefore(typed, old) !== old;
