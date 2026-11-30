import { describe, expect, it } from "vitest";
import { fileIdOf, imageMarkdown, imagesFrom, sniffImageMime, uploadErrorMessage } from "../src/files";
import { HttpError, NetworkError } from "../src/sync/transport";

const ID = "0123456789abcdef".repeat(4);

/** Minimal clipboard: text by type plus file items. */
function clipboard(text: Record<string, string>, files: File[]): DataTransfer {
  return {
    getData: (type: string) => text[type] ?? "",
    items: files.map((f) => ({ kind: "file", type: f.type, getAsFile: () => f })),
    files,
  } as unknown as DataTransfer;
}

describe("pasted images", () => {
  it("recognizes references to stored images only", () => {
    expect(fileIdOf(`/api/files/${ID}`)).toBe(ID);
    expect(fileIdOf(`/api/files/${ID.toUpperCase()}`)).toBeNull();
    expect(fileIdOf(`https://evil.example/api/files/${ID}`)).toBeNull();
    expect(fileIdOf(`/api/files/${ID}/../tokens`)).toBeNull();
    expect(fileIdOf(null)).toBeNull();
  });

  it("tells supported image types from their bytes", () => {
    expect(sniffImageMime(new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]))).toBe("image/png");
    expect(sniffImageMime(new Uint8Array([0xff, 0xd8, 0xff, 0xe0]))).toBe("image/jpeg");
    expect(sniffImageMime(new TextEncoder().encode("GIF89a"))).toBe("image/gif");
    expect(sniffImageMime(new TextEncoder().encode("RIFF\0\0\0\0WEBPVP8"))).toBe("image/webp");
    expect(sniffImageMime(new TextEncoder().encode("<svg/>"))).toBeNull();
  });

  it("takes screenshots from the clipboard, but text wins", () => {
    const shot = new File([new Uint8Array([1])], "image.png", { type: "image/png" });
    const svg = new File(["<svg/>"], "x.svg", { type: "image/svg+xml" });
    expect(imagesFrom(clipboard({}, [shot]))).toEqual([shot]);
    // "Copy image" in a browser brings HTML along, no plain text: still the image.
    expect(imagesFrom(clipboard({ "text/html": "<img src=x>" }, [shot]))).toEqual([shot]);
    // Spreadsheet cells come with a picture of themselves: paste the text.
    expect(imagesFrom(clipboard({ "text/plain": "A1\tB1" }, [shot]))).toEqual([]);
    expect(imagesFrom(clipboard({}, [svg]))).toEqual([]);
    expect(imagesFrom(null)).toEqual([]);
  });

  it("writes Markdown and German failure messages", () => {
    expect(imageMarkdown(`/api/files/${ID}`)).toBe(`![Screenshot](/api/files/${ID})`);
    expect(uploadErrorMessage(new NetworkError("dns"))).toBe("Bild nicht hochgeladen: Server nicht erreichbar.");
    expect(uploadErrorMessage(new HttpError(413, "payload_too_large", "Das Bild ist zu groß (höchstens 20 MB)."))).toBe(
      "Bild nicht hochgeladen: Das Bild ist zu groß (höchstens 20 MB).",
    );
  });
});
