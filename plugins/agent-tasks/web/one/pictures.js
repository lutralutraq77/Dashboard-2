// Large pictures in a size that the AI can use. Anything else stays as it is.

/** Longest side of a picture that is looked at in full. */
const SIDE = 2000;
/** From this many bytes a picture is worth making smaller. */
const LIGHT = 1_500_000;

/** The size that a picture is made smaller to, or null when it can stay as it is. */
export function smaller({ width, height }, bytes) {
  const by = Math.min(1, SIDE / Math.max(width, height));
  if (by === 1 && bytes <= LIGHT) return null;
  return { width: Math.max(1, Math.round(width * by)), height: Math.max(1, Math.round(height * by)) };
}

export const isPicture = (file) => /^image\/(png|jpeg|gif|webp)$/.test(file.type);

/** The files as they go to the agent. One on a server may use a picture itself, so it gets the original. */
export const readyFor = (isInBox, files) => (isInBox ? Promise.all(files.map(lighter)) : files);

export async function lighter(file) {
  if (!isPicture(file) || file.type === "image/gif") return file;
  try {
    const picture = await createImageBitmap(file);
    const size = smaller(picture, file.size);
    if (!size) return file;
    const canvas = Object.assign(document.createElement("canvas"), size);
    const type = file.type === "image/png" && file.size < 5_000_000 ? "image/png" : "image/jpeg";
    const pen = canvas.getContext("2d");
    if (type === "image/jpeg") {
      // A jpeg can't be see-through, and would show those parts in black
      pen.fillStyle = "white";
      pen.fillRect(0, 0, size.width, size.height);
    }
    pen.drawImage(picture, 0, 0, size.width, size.height);
    picture.close();
    const blob = await new Promise((done) => canvas.toBlob(done, type, 0.9));
    return blob && blob.size < file.size ? new File([blob], file.name, { type }) : file;
  } catch {
    // The program says what is wrong with it
    return file;
  }
}
