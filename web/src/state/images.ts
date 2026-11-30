// Uploading pasted images (screenshots) and showing them: the one place that talks
// to the server for them, with the failure as a toast.

import { createSignal } from "solid-js";
import type { ImageHost } from "../components/editor/tiptap";
import { imageMarkdown, imagesFrom, uploadErrorMessage } from "../files";
import { api } from "./store";
import { toast } from "./ui";

const [uploads, setUploads] = createSignal(0);

/** How many images are being uploaded right now. */
export const uploadingImages = uploads;

/** Stores an image and returns its reference (`/api/files/<id>`); a failure shows a toast and rejects. */
export async function uploadImage(file: Blob): Promise<string> {
  setUploads((n) => n + 1);
  try {
    return (await api().uploadFile(file)).url;
  } catch (err) {
    toast(uploadErrorMessage(err), "error");
    throw err;
  } finally {
    setUploads((n) => n - 1);
  }
}

/** Images for the Markdown editor. */
export const imageHost: ImageHost = {
  upload: uploadImage,
  src: (url) => api().fileSrc(url),
};

/**
 * Paste handler for plain text fields holding Markdown (comment box, Markdown source):
 * pasted images are uploaded and their Markdown replaces the selection at the time of
 * the paste. Returns false (and leaves the event alone) when nothing is an image.
 */
export function pasteImagesAsMarkdown(event: ClipboardEvent, field: HTMLTextAreaElement | HTMLInputElement, apply: (value: string) => void): boolean {
  const files = imagesFrom(event.clipboardData);
  if (files.length === 0) return false;
  event.preventDefault();
  const start = field.selectionStart ?? field.value.length;
  const end = field.selectionEnd ?? start;
  void Promise.allSettled(files.map(uploadImage)).then((results) => {
    const urls = results.flatMap((r) => (r.status === "fulfilled" ? [r.value] : []));
    if (urls.length === 0) return;
    const value = field.value;
    const at = Math.min(start, value.length);
    const md = urls.map((url) => imageMarkdown(url)).join("\n");
    apply(value.slice(0, at) + md + value.slice(Math.min(Math.max(end, at), value.length)));
  });
  return true;
}
