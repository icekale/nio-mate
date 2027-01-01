import { t } from "../../apps/web/i18n.js";
import { localFetch, shownCar } from "./local-api";
import { useEffect, useState } from "react";
import { photoAngles, photoUrl as urlOf, type PhotoAngle, type PhotoMap } from "../../apps/web/photos.js";

export type { PhotoAngle, PhotoMap };
export { photoAngles as PHOTO_ANGLES };

const EVENT = "nio-vehicle-photos";

export async function fetchVehiclePhotos(): Promise<PhotoMap | null> {
  try {
    const res = await localFetch(`/api/vehicle-photos?_=${Date.now()}`);
    if (!res.ok) return null;
    const body = (await res.json()) as { photos?: PhotoMap };
    return body.photos ?? null;
  } catch {
    return null;
  }
}

async function change(angle: PhotoAngle, init: RequestInit): Promise<PhotoMap> {
  const car = shownCar();
  const res = await localFetch(`/api/vehicle-photos/${angle}`, init);
  const body = (await res.json().catch(() => ({}))) as { ok?: boolean; error?: string; photos?: PhotoMap };
  if (!res.ok || !body.photos) throw new Error(body.error ?? t`保存失败 (${res.status})`);
  // 途中换了车的，页面上已经是另一辆的照片
  if (shownCar() === car) window.dispatchEvent(new CustomEvent<PhotoMap>(EVENT, { detail: body.photos }));
  return body.photos;
}

export const uploadVehiclePhoto = (angle: PhotoAngle, file: File) => change(angle, { method: "PUT", body: file });
export const deleteVehiclePhoto = (angle: PhotoAngle) => change(angle, { method: "DELETE" });

export const photoUrl = (angle: PhotoAngle, version: number) => urlOf(angle, version, shownCar());

export function useVehiclePhotos(): PhotoMap | null {
  const [photos, setPhotos] = useState<PhotoMap | null>(null);
  useEffect(() => {
    let alive = true;
    void fetchVehiclePhotos().then((p) => alive && setPhotos(p));
    const onChange = (event: Event) => setPhotos((event as CustomEvent<PhotoMap>).detail);
    window.addEventListener(EVENT, onChange);
    return () => {
      alive = false;
      window.removeEventListener(EVENT, onChange);
    };
  }, []);
  return photos;
}
