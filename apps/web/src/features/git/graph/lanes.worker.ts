/// <reference lib="webworker" />
import { LaneLayout, type GraphRow, type LayoutCommit } from './lanes';

export type LaneRequest =
  { type: 'reset'; paletteSize: number } | { type: 'push'; seq: number; commits: LayoutCommit[] };
export type LaneResponse = { type: 'rows'; seq: number; rows: GraphRow[]; maxLanes: number };

let layout = new LaneLayout();

self.onmessage = (e: MessageEvent<LaneRequest>) => {
  const msg = e.data;
  if (msg.type === 'reset') {
    layout = new LaneLayout(msg.paletteSize);
    return;
  }
  const rows = layout.push(msg.commits);
  (self as unknown as Worker).postMessage({
    type: 'rows',
    seq: msg.seq,
    rows,
    maxLanes: layout.maxLanes,
  } satisfies LaneResponse);
};
