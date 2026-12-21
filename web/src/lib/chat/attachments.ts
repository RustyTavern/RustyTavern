// SPDX-License-Identifier: AGPL-3.0-or-later
// Images attached to messages (MED-01). Each file is uploaded once and comes
// back as a content hash; the message carries the hashes.

import { http } from '../api/http';
import type { Attachment, Message } from '../api/types';
import { t } from '../i18n/index.svelte';

/** Matches the server's limit (crates/rt-server/src/images.rs). */
export const MAX_IMAGE_MB = 20;
/** Matches rt_store::attachments::MAX_PER_MESSAGE. */
export const MAX_IMAGES = 8;
export const IMAGE_TYPES = ['image/png', 'image/jpeg', 'image/gif', 'image/webp'];

/** The image files among what was picked, pasted or dropped. */
export function imageFiles(files: Iterable<File> | ArrayLike<File> | null | undefined): File[] {
  return files ? Array.from(files as ArrayLike<File>).filter((f) => f.type.startsWith('image/')) : [];
}

/** Why a file cannot be attached, or null when it can. */
export function checkImage(file: File): string | null {
  if (!IMAGE_TYPES.includes(file.type)) return t('chat.attach.wrongType', { name: file.name });
  if (file.size > MAX_IMAGE_MB * 1024 * 1024) return t('chat.attach.tooLarge', { name: file.name, max: String(MAX_IMAGE_MB) });
  return null;
}

export function uploadImage(file: File): Promise<Attachment> {
  return http.upload<Attachment>('/api/attachments', file);
}

export function thumbUrl(hash: string): string {
  return `/api/images/${hash}/medium`;
}

export function imageUrl(hash: string): string {
  return `/api/images/${hash}`;
}

/** The hashes of a message's images, in order. */
export function imagesOf(m: Pick<Message, 'parts'>): string[] {
  return m.parts.filter((p) => p.kind === 'image').map((p) => p.content);
}
