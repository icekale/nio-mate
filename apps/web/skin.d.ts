import type { Brand } from "./nav.js";

/** auto：跟随正在看的车的品牌 */
export type SkinChoice = "auto" | Brand;

export const skins: { id: SkinChoice; label: string; bar?: string; scene?: string }[];
export function readChoice(): SkinChoice;
export function showSkin(choice?: SkinChoice, brand?: Brand): void;
export function chooseSkin(choice: SkinChoice): void;
export function dressLogin(brand: Brand | ""): void;
export function followBrand(brand: Brand): void;
