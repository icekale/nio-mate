import type { PageId } from "./nav.js";
export function showPage(container: HTMLElement, key: string, page: PageId, ready: (page: Document) => void, until?: number, every?: boolean, part?: string): void;
