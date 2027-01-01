import { useEffect, useRef } from "react";
import { showPhotos, type PhotoMap } from "../../apps/web/photos.js";
import { shownCar } from "../lib/local-api";

/** 车主自己上传的照片，左右拖动或点按钮换角度 */
export function OwnPhotos({ photos }: { photos: PhotoMap }) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => { if (box.current) showPhotos(box.current, photos, shownCar()); }, [photos]);
  return <div ref={box} className="own-photos" />;
}
