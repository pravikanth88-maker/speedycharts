// Shared-memory input block between the main thread (writer) and the chart host (reader).
//
// The main thread writes pointer, button and size state on every DOM event; the host
// reads it once per frame. No message per mouse move, so input reaches the next frame.
// A sequence counter works as a seqlock: odd while writing, even when stable.
//
// Layout (112 bytes):
//   i32[0]  seq           i32[1] buttons     i32[2] inside (0/1)   i32[3] doubleClicks
//   f32[4]  pointerX      f32[5] pointerY    f32[6] cssWidth       f32[7] cssHeight
//   f32[8]  devicePixelRatio                 i32[9] asleep (0/1)
//   f64[5]  eventTime (ms, absolute: performance.timeOrigin + performance.now())
//   f64[6]  wheelTotal (running sum of wheel delta in pixels)
//   f64[7]  dragTotalX (running sum of horizontal movement while the primary button is down)
//   f64[8]  dragTotalY (the same, vertical)
//   i32[18] keyPan (running sum: +1 per right arrow, -1 per left arrow)
//   i32[19] keyZoom (running sum: +1 zoom in, -1 zoom out)
//   i32[20] keyHome (running count)            i32[21] keyEnd (running count)
//   i32[22] presses (running count of primary-button presses)
//   f32[23] pressX     f32[24] pressY  (where the latest press started)
//
// `asleep` is set by a reader that has stopped reading once a frame; the writer clears it and
// sends a message to wake the reader.
//
// Wheel, drags, keys and double-clicks are running totals, so the reader applies the change since
// its last frame and no event is lost or applied twice.

export const CONTROL_BLOCK_BYTES = 112;

export interface InputSnapshot {
  seq: number;
  buttons: number;
  inside: boolean;
  pointerX: number;
  pointerY: number;
  cssWidth: number;
  cssHeight: number;
  dpr: number;
  /** Absolute time of the DOM event that produced this state (ms since epoch). */
  eventTime: number;
  /** Running sum of wheel delta, in pixels. */
  wheelTotal: number;
  /** Running count of double-clicks. */
  doubleClicks: number;
  /** Running sum of horizontal pointer movement with the primary button held, in pixels. */
  dragTotalX: number;
  /** Running sum of vertical pointer movement with the primary button held, in pixels. */
  dragTotalY: number;
  keyPan: number;
  keyZoom: number;
  keyHome: number;
  keyEnd: number;
  /** Running count of primary-button presses, and where the latest one started. */
  presses: number;
  pressX: number;
  pressY: number;
}

export function emptySnapshot(): InputSnapshot {
  return { seq: 0, buttons: 0, inside: false, pointerX: 0, pointerY: 0, cssWidth: 1, cssHeight: 1, dpr: 1, eventTime: 0, wheelTotal: 0, doubleClicks: 0, dragTotalX: 0, dragTotalY: 0, keyPan: 0, keyZoom: 0, keyHome: 0, keyEnd: 0, presses: 0, pressX: 0, pressY: 0 };
}

/** Absolute timestamp comparable across the main thread and workers. */
export function absNow(): number {
  return performance.timeOrigin + performance.now();
}

export class ControlBlockWriter {
  private readonly i32: Int32Array;
  private readonly f32: Float32Array;
  private readonly f64: Float64Array;

  constructor(readonly buffer: SharedArrayBuffer) {
    this.i32 = new Int32Array(buffer);
    this.f32 = new Float32Array(buffer);
    this.f64 = new Float64Array(buffer);
  }

  /** Returns true if the reader is asleep and has to be woken. */
  write(s: Omit<InputSnapshot, "seq">): boolean {
    const seq = Atomics.load(this.i32, 0);
    Atomics.store(this.i32, 0, seq + 1); // odd: writing
    this.i32[1] = s.buttons;
    this.i32[2] = s.inside ? 1 : 0;
    this.i32[3] = s.doubleClicks;
    this.f32[4] = s.pointerX;
    this.f32[5] = s.pointerY;
    this.f32[6] = s.cssWidth;
    this.f32[7] = s.cssHeight;
    this.f32[8] = s.dpr;
    this.f64[5] = s.eventTime;
    this.f64[6] = s.wheelTotal;
    this.f64[7] = s.dragTotalX;
    this.f64[8] = s.dragTotalY;
    this.i32[18] = s.keyPan;
    this.i32[19] = s.keyZoom;
    this.i32[20] = s.keyHome;
    this.i32[21] = s.keyEnd;
    this.i32[22] = s.presses;
    this.f32[23] = s.pressX;
    this.f32[24] = s.pressY;
    Atomics.store(this.i32, 0, seq + 2); // even: stable
    return Atomics.exchange(this.i32, 9, 0) === 1;
  }
}

export class ControlBlockReader {
  private readonly i32: Int32Array;
  private readonly f32: Float32Array;
  private readonly f64: Float64Array;
  private last: InputSnapshot = emptySnapshot();

  constructor(buffer: SharedArrayBuffer) {
    this.i32 = new Int32Array(buffer);
    this.f32 = new Float32Array(buffer);
    this.f64 = new Float64Array(buffer);
  }

  /** Say that reading stops. False if input has come since the last read: read on. */
  sleep(): boolean {
    Atomics.store(this.i32, 9, 1);
    if (Atomics.load(this.i32, 0) === this.last.seq) return true;
    Atomics.store(this.i32, 9, 0);
    return false;
  }

  /** Latest consistent snapshot; returns the previous one if a write is in progress. */
  read(): InputSnapshot {
    for (let attempt = 0; attempt < 3; attempt++) {
      const s1 = Atomics.load(this.i32, 0);
      if (s1 & 1) continue;
      if (s1 === this.last.seq) return this.last;
      const snap: InputSnapshot = {
        seq: s1,
        buttons: this.i32[1] ?? 0,
        inside: this.i32[2] === 1,
        pointerX: this.f32[4] ?? 0,
        pointerY: this.f32[5] ?? 0,
        cssWidth: this.f32[6] ?? 1,
        cssHeight: this.f32[7] ?? 1,
        dpr: this.f32[8] ?? 1,
        eventTime: this.f64[5] ?? 0,
        wheelTotal: this.f64[6] ?? 0,
        doubleClicks: this.i32[3] ?? 0,
        dragTotalX: this.f64[7] ?? 0,
        dragTotalY: this.f64[8] ?? 0,
        keyPan: this.i32[18] ?? 0,
        keyZoom: this.i32[19] ?? 0,
        keyHome: this.i32[20] ?? 0,
        keyEnd: this.i32[21] ?? 0,
        presses: this.i32[22] ?? 0,
        pressX: this.f32[23] ?? 0,
        pressY: this.f32[24] ?? 0,
      };
      if (Atomics.load(this.i32, 0) === s1) {
        this.last = snap;
        return snap;
      }
    }
    return this.last;
  }
}
