type Size = { w: number; h: number };

/** The scale at which all of the picture is seen; a small one keeps its own size. */
export function fitScale(picture: Size, room: Size): number {
  if (!(picture.w > 0 && picture.h > 0)) return 1;
  return Math.max(0.01, Math.min(1, room.w / picture.w, room.h / picture.h));
}

/** One step larger or smaller: never below "fits", at most 4× (or 4 × "fits"). */
export function zoomStep(scale: number, fit: number, dir: 1 | -1): number {
  const next = dir > 0 ? scale * 1.5 : scale / 1.5;
  return Math.min(Math.max(next, fit), Math.max(4, fit * 4));
}
