import React from 'react';
import {
  AbsoluteFill,
  Img,
  useCurrentFrame,
  useVideoConfig,
} from 'remotion';
import {rand01} from './ScreenShake';

export type CameraMove = 'push-in' | 'pull-out' | 'orbit' | 'dolly' | 'float';

export type ParallaxCameraProps = {
  /** Image source: a `staticFile()` path or any URL `<Img>` accepts. */
  src: string;
  /** Camera move. Defaults to `push-in`. */
  move?: CameraMove;
  /** Global multiplier for all motion. Defaults to 1. */
  intensity?: number;
  /** Effect length in frames. Defaults to the whole composition. */
  duration?: number;
  /** First active frame. Defaults to 0. */
  delay?: number;
  /** Seamless ping-pong loop: the move goes forth and back and ends where it
   * started, so any duration loops without a cut. Defaults to false. */
  loop?: boolean;
  /** Forth-and-back cycles across `duration` when `loop` is on. Defaults to 2. */
  cycles?: number;
  /** Deterministic seed. The same frame always renders the same transform. */
  seed?: number;
  /** CSS perspective distance in px. Defaults to 1200. */
  perspective?: number;
  /** Base overscale that hides edges while the camera moves. */
  scale?: number;
  style?: React.CSSProperties;
};

const smoothstep = (t: number) => t * t * (3 - 2 * t);
const lerp = (from: number, to: number, t: number) => from + (to - from) * t;

/** Slow smooth noise for the floating layer: no jolts, eased between keys. */
const driftTrack = (
  timeSec: number,
  frequency: number,
  seed: number,
  channel: number,
) => {
  const pos = Math.max(0, timeSec) * frequency;
  const k0 = Math.floor(pos);
  const frac = smoothstep(pos - k0);
  const a = rand01(seed, k0, channel) * 2 - 1;
  const b = rand01(seed, k0 + 1, channel) * 2 - 1;
  return a * (1 - frac) + b * frac;
};

type Camera = {
  x: number;
  y: number;
  z: number;
  rotX: number;
  rotY: number;
  zoom: number;
};

/**
 * Cinematic 2.5D camera over a static image. Two copies of the same picture
 * form depth planes inside a real CSS perspective: the back plane (enlarged,
 * softened, darkened) moves slower than the sharp front plane, so pans and
 * rotations read as parallax. Every value derives from the current frame and
 * the seed, so renders are bit-for-bit deterministic.
 */
export const ParallaxCamera: React.FC<ParallaxCameraProps> = ({
  src,
  move = 'push-in',
  intensity = 1,
  duration,
  delay = 0,
  loop = false,
  cycles = 2,
  seed = 11,
  perspective = 1200,
  scale = 1.12,
  style,
}) => {
  const frame = useCurrentFrame();
  const {fps, durationInFrames} = useVideoConfig();
  const total = duration ?? Math.max(1, durationInFrames - delay);
  const local = Math.min(Math.max(frame - delay, 0), total);
  const t = total <= 1 ? 1 : local / (total - 1);
  // Loop mode folds time into a forth-and-back triangle: every layer of motion
  // derives from it, so the last frame matches the first and any duration
  // repeats seamlessly.
  const phase = loop ? ((t * Math.max(1, cycles)) % 2 + 2) % 2 : t;
  const tri = loop ? (phase < 1 ? phase : 2 - phase) : phase;
  const e = smoothstep(tri);
  // In loop mode the float runs on loop time too, otherwise the sway would
  // jump at the boundary. The span is arbitrary: tri returns to 0 either way.
  const timeSec = loop ? tri * 10 : local / fps;
  const i = intensity;

  // Gentle perpetual float under every move, faded at both ends.
  const floatEnv = smoothstep(Math.min(1, t / 0.12)) * smoothstep(Math.min(1, (1 - t) / 0.12));
  const fx = driftTrack(timeSec, 0.9, seed, 10) * 14 * i * floatEnv;
  const fy = driftTrack(timeSec, 0.7, seed, 11) * 10 * i * floatEnv;
  const frx = driftTrack(timeSec, 0.6, seed, 12) * 0.8 * i * floatEnv;
  const fry = driftTrack(timeSec, 0.8, seed, 13) * 1.0 * i * floatEnv;

  let cam: Camera;
  switch (move) {
    case 'pull-out':
      cam = {
        x: lerp(-30, 30, e) * i + fx,
        y: lerp(18, -18, e) * i + fy,
        z: lerp(110, 0, e) * i,
        rotX: lerp(-3, 1.5, e) * i + frx,
        rotY: lerp(4, -2, e) * i + fry,
        zoom: lerp(0.1, 0, e),
      };
      break;
    case 'orbit':
      cam = {
        x: fx,
        y: fy,
        z: Math.sin(t * Math.PI) * 40 * i,
        rotX: lerp(4, -4, e) * i + frx,
        rotY: lerp(-8, 8, e) * i + fry,
        zoom: Math.sin(t * Math.PI) * 0.03,
      };
      break;
    case 'dolly':
      cam = {
        x: lerp(70, -70, e) * i + fx,
        y: lerp(-24, 24, e) * i + fy,
        z: 0,
        rotX: lerp(1.5, -1.5, e) * i + frx,
        rotY: lerp(-3, 3, e) * i + fry,
        zoom: 0.02,
      };
      break;
    case 'float':
      cam = {
        x: driftTrack(timeSec, 0.5, seed, 20) * 26 * i,
        y: driftTrack(timeSec, 0.4, seed, 21) * 18 * i,
        z: 24 * i * (0.5 + 0.5 * Math.sin((local / fps) * 0.5)),
        rotX: driftTrack(timeSec, 0.45, seed, 22) * 2 * i,
        rotY: driftTrack(timeSec, 0.55, seed, 23) * 2.4 * i,
        zoom: 0,
      };
      break;
    case 'push-in':
    default:
      cam = {
        x: lerp(30, -30, e) * i + fx,
        y: lerp(-18, 18, e) * i + fy,
        z: lerp(0, 110, e) * i,
        rotX: lerp(1.5, -3, e) * i + frx,
        rotY: lerp(-4, 2, e) * i + fry,
        zoom: lerp(0, 0.1, e),
      };
      break;
  }

  // The far plane travels at less than half speed: that ratio is the parallax.
  const back: Camera = {
    x: cam.x * 0.4,
    y: cam.y * 0.4,
    z: cam.z * 0.4 - 90,
    rotX: cam.rotX * 0.5,
    rotY: cam.rotY * 0.5,
    zoom: cam.zoom * 0.4,
  };

  const transformOf = (c: Camera, extraScale: number) =>
    `translate3d(${c.x.toFixed(2)}px, ${c.y.toFixed(2)}px, ${c.z.toFixed(2)}px) ` +
    `rotateX(${c.rotX.toFixed(3)}deg) rotateY(${c.rotY.toFixed(3)}deg) ` +
    `scale(${(scale + c.zoom) * extraScale})`;

  const cover: React.CSSProperties = {
    width: '100%',
    height: '100%',
    objectFit: 'cover',
  };

  return (
    <AbsoluteFill
      style={{backgroundColor: 'black', perspective: `${perspective}px`, ...style}}
    >
      <AbsoluteFill style={{transformStyle: 'preserve-3d'}}>
        <AbsoluteFill style={{transform: transformOf(back, 1.08)}}>
          <Img
            src={src}
            style={{
              ...cover,
              filter: 'blur(6px) brightness(0.6) saturate(1.1)',
            }}
          />
        </AbsoluteFill>
        <AbsoluteFill style={{transform: transformOf(cam, 1)}}>
          <Img src={src} style={cover} />
        </AbsoluteFill>
      </AbsoluteFill>
      <AbsoluteFill
        style={{
          background:
            'radial-gradient(ellipse at center, rgba(0,0,0,0) 55%, rgba(0,0,0,0.45) 100%)',
        }}
      />
    </AbsoluteFill>
  );
};
