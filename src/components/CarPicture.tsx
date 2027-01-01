import { t } from "../../apps/web/i18n.js";
import { useState } from "react";
import type { Brand } from "../../apps/web/nav.js";
import { modelCode } from "../lib/car-model";
import type { NioCar } from "../lib/nio-account";

/** 网页版不用 Vite 打包，图片在 /cars/ 下，不认识的车型会加载失败 */
const pictures = import.meta.env ? import.meta.glob<string>("../../apps/web/cars/*.webp", { eager: true, query: "?url", import: "default" }) : null;

export function modelPicture(car?: Partial<NioCar>, small = false): string | undefined {
  const code = modelCode(car);
  const name = code + (small ? "-small" : "") + ".webp";
  return pictures ? pictures["../../apps/web/cars/" + name] : code && "/cars/" + name;
}

/** 优先用蔚来返回的实车图（颜色、轮圈与实车一致），没有或加载失败时用车型示意图 */
export function CarPicture({ car, small, decorative, fallback = null }: {
  car?: Partial<NioCar>;
  small?: boolean;
  decorative?: boolean;
  fallback?: React.ReactNode;
}) {
  const [failed, setFailed] = useState<string[]>([]);
  const own = car?.image && car.image + (small ? "&size=small" : "");
  const src = [own, modelPicture(car, small)].find(address => address && !failed.includes(address));
  if (!src) return fallback;
  const label = (car?.model || car?.name) + (src === own ? t` 外观图` : t` 车型示意图`);
  return <img key={src} src={src} fetchPriority={small ? "auto" : "high"} draggable={false}
    alt={decorative ? "" : label} onError={() => setFailed(list => [...list, src])} />;
}

const brandCars: Record<Brand, string> = { nio: "ES6", onvo: "L90", firefly: "Firefly" };

/** 还没有车时的图：知道品牌就是它的车，不知道时三个品牌各一辆 */
export function BrandPicture({ brand }: { brand?: Brand }) {
  const models = brand ? [brandCars[brand]] : Object.values(brandCars);
  return <div className="brand-art">{models.map(model => <CarPicture key={model} car={{ model }} decorative />)}</div>;
}
