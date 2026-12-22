// Story frames to a GIF or a video file. Loaded only when someone exports.
import { applyPalette, GIFEncoder, quantize } from "gifenc";
import * as mp4 from "mp4-muxer";
import * as webm from "webm-muxer";

export interface FrameSink {
  /** Add a picture shown for `secs`. */
  add(frame: OffscreenCanvas, secs: number): Promise<void>;
  finish(): Promise<{ data: BlobPart; type: string; ext: string }>;
}

export function gifSink(): FrameSink {
  const gif = GIFEncoder();
  return {
    async add(frame, secs) {
      const { width, height } = frame;
      const { data } = frame.getContext("2d")!.getImageData(0, 0, width, height);
      const palette = quantize(data, 256);
      gif.writeFrame(applyPalette(data, palette), width, height, { palette, delay: Math.max(20, Math.round(secs * 1000)) });
      // Let the page breathe between frames.
      await new Promise((r) => setTimeout(r));
    },
    async finish() {
      gif.finish();
      return { data: gif.bytes() as Uint8Array<ArrayBuffer>, type: "image/gif", ext: "gif" };
    },
  };
}

const FPS = 20;
const CODECS = [
  { codec: "avc1.640028", kind: "mp4" },
  { codec: "avc1.4d0028", kind: "mp4" },
  { codec: "avc1.42001f", kind: "mp4" },
  { codec: "vp09.00.41.08", kind: "webm" },
] as const;

/** MP4 (H.264) where the system can encode it, else WebM (VP9). */
export async function videoSink(width: number, height: number): Promise<FrameSink> {
  if (typeof VideoEncoder === "undefined") throw new Error("This browser cannot make videos. Export a GIF instead.");
  const config = { width, height, framerate: FPS, bitrate: Math.round(width * height * 3) };
  let pick: (typeof CODECS)[number] | null = null;
  for (const c of CODECS) {
    if ((await VideoEncoder.isConfigSupported({ ...config, codec: c.codec }).catch(() => null))?.supported) {
      pick = c;
      break;
    }
  }
  if (!pick) throw new Error("This system has no video encoder the browser can use. Export a GIF instead.");
  const isMp4 = pick.kind === "mp4";
  const target = isMp4 ? new mp4.ArrayBufferTarget() : new webm.ArrayBufferTarget();
  const muxer = isMp4
    ? new mp4.Muxer({ target: target as mp4.ArrayBufferTarget, video: { codec: "avc", width, height }, fastStart: "in-memory" })
    : new webm.Muxer({ target: target as webm.ArrayBufferTarget, video: { codec: "V_VP9", width, height } });
  let failed: Error | null = null;
  const encoder = new VideoEncoder({
    output: (chunk, meta) => muxer.addVideoChunk(chunk, meta as never),
    error: (e) => (failed = e),
  });
  encoder.configure({ ...config, codec: pick.codec });
  let n = 0;
  let due = 0;
  return {
    async add(frame, secs) {
      due += secs * FPS;
      // Repeated frames cost almost nothing, and every player handles a steady rate.
      while (n < Math.max(1, Math.round(due))) {
        if (failed) throw failed;
        const v = new VideoFrame(frame, { timestamp: Math.round((n * 1e6) / FPS), duration: Math.round(1e6 / FPS) });
        encoder.encode(v, { keyFrame: n % (FPS * 4) === 0 });
        v.close();
        n++;
      }
      while (encoder.encodeQueueSize > 30) await new Promise((r) => setTimeout(r, 10));
    },
    async finish() {
      await encoder.flush();
      if (failed) throw failed;
      encoder.close();
      muxer.finalize();
      return { data: target.buffer, type: isMp4 ? "video/mp4" : "video/webm", ext: pick.kind };
    },
  };
}
