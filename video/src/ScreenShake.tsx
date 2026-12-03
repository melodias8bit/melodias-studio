import React from 'react';
import {
  AbsoluteFill,
  Img,
  interpolate,
  useCurrentFrame,
  useVideoConfig,
} from 'remotion';

export type ShakeIntensity = 'subtle' | 'medium' | 'heavy';

export type ScreenShakePreset = {
  /** Peak translation in px at 1080p. */
  intensity: number;
  /** Peak rotation in degrees. */
  rotation: number;
  /** Noise keyframes per second. */
  frequency: number;
  /** Envelope exponent: higher values fade faster. */
  decay: number;
};

export const SHAKE_PRESETS: Record<ShakeIntensity, ScreenShakePreset> = {
  // Gentle camera vibration for ambient beds.
  subtle: {intensity: 6, rotation: 0.3, frequency: 8, decay: 1.5},
  // Noticeable shake for action scenes.
  medium: {intensity: 18, rotation: 0.8, frequency: 12, decay: 1.2},
  // Strong impact shake for hits and dramatic transitions.
  heavy: {intensity: 42, rotation: 1.8, frequency: 16, decay: 1.0},
};

export type ScreenShakeProps = {
  /** Image source: a `staticFile()` path or any URL `<Img>` accepts. */
  src: string;
  /** Peak px offset, or one of the `subtle` / `medium` / `heavy` presets. */
  intensity?: number | ShakeIntensity;
  /** Effect length in frames. Defaults to the whole composition. */
  duration?: number;
  /** First active frame. Defaults to 0. */
  delay?: number;
  /** Noise keyframes per second. Defaults to the preset value. */
  frequency?: number;
  /** Envelope exponent. Defaults to the preset value. */
  decay?: number;
  /** Peak rotation in degrees. Defaults to the preset value. */
  rotation?: number;
  /** Deterministic seed. The same frame always renders the same transform. */
  seed?: number;
  /** Static overscale that hides edges while shaking. Defaults to 1.1. */
  scale?: number;
  style?: React.CSSProperties;
};

const smoothstep = (t: number) => t * t * (3 - 2 * t);

/** Deterministic PRNG (mulberry32): no `Math.random`, same input, same output. */
export const rand01 = (seed: number, key: number, channel: number) => {
  let a = (seed * 374761393 + key * 668265263 + channel * 2246822519) | 0;
  a = (a ^ (a >>> 13)) | 0;
  a = Math.imul(a, 1274126177);
  a = (a ^ (a >>> 16)) >>> 0;
  return a / 4294967295;
};

const hash01 = rand01;

const symmetric = (seed: number, key: number, channel: number) =>
  hash01(seed, key, channel) * 2 - 1;

/**
 * Smooth irregular noise: random values at keyframe boundaries, blended with
 * a smoothstep so motion never snaps. A second sparse track adds occasional
 * stronger jolts on top of the micro-movement.
 */
const shakeTrack = (
  timeSec: number,
  frequency: number,
  seed: number,
  channel: number,
) => {
  const pos = Math.max(0, timeSec) * frequency;
  const k0 = Math.floor(pos);
  const frac = smoothstep(pos - k0);
  const micro =
    symmetric(seed, k0, channel) * (1 - frac) +
    symmetric(seed, k0 + 1, channel) * frac;
  const slowPos = Math.max(0, timeSec) * (frequency / 4);
  const s0 = Math.floor(slowPos);
  const sfrac = smoothstep(slowPos - s0);
  const joltAt = (k: number) => {
    const gate = hash01(seed + 911, k, channel);
    return gate < 0.22 ? symmetric(seed + 1487, k, channel) * 1.6 : 0;
  };
  const jolt = joltAt(s0) * (1 - sfrac) + joltAt(s0 + 1) * sfrac;
  return micro * 0.7 + jolt * 0.6;
};

/**
 * Cinematic screen shake for a static image. The picture stays centered with
 * its aspect ratio preserved; a slight overscale covers the edges while it
 * moves. Everything derives from the current frame and the seed, so renders
 * are bit-for-bit deterministic.
 */
export const ScreenShake: React.FC<ScreenShakeProps> = ({
  src,
  intensity = 'medium',
  duration,
  delay = 0,
  frequency,
  decay,
  rotation,
  seed = 7,
  scale = 1.1,
  style,
}) => {
  const frame = useCurrentFrame();
  const {fps, durationInFrames} = useVideoConfig();
  const total = duration ?? Math.max(1, durationInFrames - delay);
  const local = Math.min(Math.max(frame - delay, 0), total);
  const t = total <= 1 ? 1 : local / (total - 1);

  const preset: ScreenShakePreset =
    typeof intensity === 'string'
      ? SHAKE_PRESETS[intensity]
      : {...SHAKE_PRESETS.medium, intensity};
  const freq = frequency ?? preset.frequency;
  const dec = decay ?? preset.decay;
  const rot = rotation ?? preset.rotation;

  // Natural envelope: quick ease-in so the effect never pops, exponential
  // decay so it settles instead of cutting off.
  const envelope =
    smoothstep(Math.min(1, t / 0.08)) * Math.pow(1 - t, dec);
  const timeSec = local / fps;
  const x = shakeTrack(timeSec, freq, seed, 0) * preset.intensity * envelope;
  const y = shakeTrack(timeSec, freq, seed, 1) * preset.intensity * envelope;
  const r = shakeTrack(timeSec, freq, seed, 2) * rot * envelope;

  return (
    <AbsoluteFill style={{backgroundColor: 'black', ...style}}>
      <AbsoluteFill
        style={{
          transform: `scale(${scale}) translate3d(${x.toFixed(2)}px, ${y.toFixed(2)}px, 0) rotate(${r.toFixed(3)}deg)`,
        }}
      >
        <Img
          src={src}
          style={{width: '100%', height: '100%', objectFit: 'cover'}}
        />
      </AbsoluteFill>
    </AbsoluteFill>
  );
};
