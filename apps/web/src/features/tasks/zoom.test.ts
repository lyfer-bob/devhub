import { expect, test } from 'vitest';
import { fitScale, zoomStep } from './zoom';

const room = { w: 1000, h: 800 };

test('every shape fits the room, small pictures keep their size', () => {
  for (const p of [
    { w: 2368, h: 2036 },
    { w: 400, h: 9000 },
    { w: 9000, h: 300 },
  ]) {
    const s = fitScale(p, room);
    expect(p.w * s).toBeLessThanOrEqual(1000.001);
    expect(p.h * s).toBeLessThanOrEqual(800.001);
  }
  expect(fitScale({ w: 20, h: 20 }, room)).toBe(1);
  expect(fitScale({ w: 0, h: 0 }, room)).toBe(1);
});

test('steps stay between "fits" and 4×', () => {
  expect(zoomStep(0.5, 0.5, -1)).toBe(0.5);
  expect(zoomStep(0.6, 0.5, -1)).toBe(0.5);
  expect(zoomStep(3.5, 0.5, 1)).toBe(4);
  expect(zoomStep(4, 0.5, 1)).toBe(4);
});
