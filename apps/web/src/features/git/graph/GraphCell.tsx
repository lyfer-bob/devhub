import { memo } from 'react';
import { laneColor } from '../colors';
import { BOTTOM, type GraphRow } from './lanes';

export const ROW_H = 40;
export const LANE_W = 16;
export const LANE_X0 = 14;
export const MAX_DRAWN_LANES = 24;

export const laneX = (l: number) => LANE_X0 + l * LANE_W;

export function graphWidth(maxLanes: number) {
  return LANE_X0 * 2 + (Math.min(maxLanes, MAX_DRAWN_LANES) - 1) * LANE_W;
}

/** SVG path for one half-row segment. Straight when the lane doesn't change, a smooth S-curve when it does. */
export function segPath(half: number, from: number, to: number, h = ROW_H): string {
  const x1 = laneX(from);
  const x2 = laneX(to);
  const y1 = half === BOTTOM ? h / 2 : 0;
  const y2 = half === BOTTOM ? h : h / 2;
  if (x1 === x2) return `M${x1} ${y1}V${y2}`;
  const my = (y1 + y2) / 2;
  return `M${x1} ${y1}C${x1} ${my} ${x2} ${my} ${x2} ${y2}`;
}

export const GraphCell = memo(function GraphCell({ row, width }: { row: GraphRow; width: number }) {
  const paths = [];
  for (let i = 0; i < row.segs.length; i += 4) {
    const [half, from, to, color] = [
      row.segs[i]!,
      row.segs[i + 1]!,
      row.segs[i + 2]!,
      row.segs[i + 3]!,
    ];
    if (from >= MAX_DRAWN_LANES || to >= MAX_DRAWN_LANES) continue;
    paths.push(<path key={i} d={segPath(half, from, to)} stroke={laneColor(color)} />);
  }
  const cx = laneX(Math.min(row.lane, MAX_DRAWN_LANES - 1));
  const c = laneColor(row.color);
  return (
    <svg className="gcell" width={width} height={ROW_H} aria-hidden="true">
      <g fill="none" strokeWidth={2.2}>
        {paths}
      </g>
      {row.merge ? (
        <circle cx={cx} cy={ROW_H / 2} r={6} fill="var(--panel)" stroke={c} strokeWidth={2.5} />
      ) : (
        <circle cx={cx} cy={ROW_H / 2} r={5.5} fill={c} stroke="var(--panel)" strokeWidth={2} />
      )}
    </svg>
  );
});
