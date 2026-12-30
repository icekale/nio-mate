export type SkinId = "nio" | "onvo" | "firefly";

export const skins: { id: SkinId; label: string; bar: string }[];
export function readSkin(): SkinId;
export function showSkin(id?: SkinId): void;
export function chooseSkin(id: SkinId): void;
