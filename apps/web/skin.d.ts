import type { Brand } from "./nav.js";

/** auto：跟随登录账号的品牌 */
export type SkinChoice = "auto" | Brand;

export const skins: { id: SkinChoice; label: string; bar?: string }[];
export function readChoice(): SkinChoice;
export function showSkin(choice?: SkinChoice, brand?: Brand): void;
export function chooseSkin(choice: SkinChoice): void;
export function followBrand(brand: Brand): void;
