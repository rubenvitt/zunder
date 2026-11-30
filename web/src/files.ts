// Pasted images (screenshots): helpers shared by the Markdown editor, the comment
// box and quick capture. The server stores an image under the SHA-256 of its bytes
// and the Markdown references it as `/api/files/<id>` (contract 3, `/api/files`).

const FILE_URL = /^\/api\/files\/([0-9a-f]{64})$/;

/** The file ID of a reference to a stored image, or null for any other URL. */
export function fileIdOf(url: string | null | undefined): string | null {
  return (url && FILE_URL.exec(url)?.[1]) || null;
}

/** The media type of a supported image (PNG, JPEG, GIF, WebP) from its leading bytes. */
export function sniffImageMime(bytes: Uint8Array): string | null {
  const starts = (sig: number[], at = 0) => sig.every((b, i) => bytes[at + i] === b);
  if (starts([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])) return "image/png";
  if (starts([0xff, 0xd8, 0xff])) return "image/jpeg";
  if (starts([0x47, 0x49, 0x46, 0x38])) return "image/gif";
  if (starts([0x52, 0x49, 0x46, 0x46]) && starts([0x57, 0x45, 0x42, 0x50], 8)) return "image/webp";
  return null;
}

const IMAGE_TYPES = new Set(["image/png", "image/jpeg", "image/gif", "image/webp"]);

/**
 * The images to paste or drop from a clipboard or drag. Text wins: content that also
 * carries plain text (e.g. cells copied from a spreadsheet, which come with a picture
 * of themselves) pastes as text, as before.
 */
export function imagesFrom(data: DataTransfer | null | undefined): File[] {
  if (!data) return [];
  if (data.getData("text/plain").trim()) return [];
  const files: File[] = [];
  for (const item of Array.from(data.items ?? [])) {
    if (item.kind !== "file" || !IMAGE_TYPES.has(item.type)) continue;
    const file = item.getAsFile();
    if (file) files.push(file);
  }
  if (files.length === 0) {
    for (const file of Array.from(data.files ?? [])) if (IMAGE_TYPES.has(file.type)) files.push(file);
  }
  return files;
}

/** Alt text of pasted images. */
export const IMAGE_ALT = "Screenshot";

/** The Markdown for a stored image. */
export function imageMarkdown(url: string, alt = IMAGE_ALT): string {
  return `![${alt}](${url})`;
}

/** A failed upload as a short German message for a toast. */
export function uploadErrorMessage(err: unknown): string {
  const detail = err instanceof Error && err.message ? err.message : "Unbekannter Fehler.";
  if (err instanceof Error && err.name === "NetworkError") return "Bild nicht hochgeladen: Server nicht erreichbar.";
  return `Bild nicht hochgeladen: ${detail}`;
}
