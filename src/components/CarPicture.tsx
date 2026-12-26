import { useState } from "react";
import type { NioCar } from "../lib/nio-account";

const pictures = import.meta.glob<string>("../../apps/web/cars/*.webp", { eager: true, query: "?url", import: "default" });

function modelPicture(car?: Partial<NioCar>, small = false): string | undefined {
  const model = [car?.model, car?.name].map(label =>
    label?.toUpperCase().replace(/\s/g, "").replace("TOURING", "T").match(/E[SCT]\dT?/)?.[0]).find(Boolean);
  return pictures["../../apps/web/cars/" + model + (small ? "-small" : "") + ".webp"];
}

/** 优先用蔚来返回的实车图（颜色、轮圈与实车一致），没有或加载失败时用车型示意图 */
export function CarPicture({ car, small, decorative, fallback = null }: {
  car?: Partial<NioCar>;
  small?: boolean;
  decorative?: boolean;
  fallback?: React.ReactNode;
}) {
  const [failed, setFailed] = useState<string>();
  const own = car?.image && car.image !== failed ? car.image + (small ? "&size=small" : "") : undefined;
  const src = own ?? modelPicture(car, small);
  if (!src) return fallback;
  const label = (car?.model || car?.name) + (own ? " 外观图" : " 车型示意图");
  return <img key={src} src={src} fetchPriority={small ? "auto" : "high"} draggable={false}
    alt={decorative ? "" : label} onError={() => own && setFailed(car?.image)} />;
}
