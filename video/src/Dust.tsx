import React from 'react';
import {AbsoluteFill, useCurrentFrame, useVideoConfig} from 'remotion';
import {rand01} from './ScreenShake';

export type DustProps = {
  count?: number;
  seed?: number;
  opacity?: number;
};

/**
 * A few slow dust motes drifting upward, drawn as soft radial dots with a
 * screen blend. Fully procedural (no video assets) and deterministic: every
 * mote derives from the seed, so the same frame always renders the same.
 */
export const Dust: React.FC<DustProps> = ({
  count = 32,
  seed = 21,
  opacity = 0.45,
}) => {
  const frame = useCurrentFrame();
  const {durationInFrames} = useVideoConfig();

  const motes = Array.from({length: count}, (_, i) => {
    const x0 = rand01(seed, i, 0);
    const phase = rand01(seed, i, 1);
    const size = 1.5 + rand01(seed, i, 2) * 3.5;
    const speed = 0.6 + rand01(seed, i, 3) * 0.8;
    const progress = (frame / Math.max(1, durationInFrames) / speed + phase) % 1;
    const sway =
      Math.sin(frame * 0.02 * speed + phase * Math.PI * 2) * 24;
    const twinkle = 0.5 + 0.5 * Math.sin(frame * 0.05 * speed + phase * 12);
    return {x0, progress, sway, size, twinkle};
  });

  return (
    <AbsoluteFill style={{mixBlendMode: 'screen', pointerEvents: 'none'}}>
      {motes.map((mote, i) => (
        <div
          key={i}
          style={{
            position: 'absolute',
            left: `${(mote.x0 * 100).toFixed(2)}%`,
            top: `${((1 - mote.progress) * 110 - 5).toFixed(2)}%`,
            width: mote.size,
            height: mote.size,
            borderRadius: '50%',
            background:
              'radial-gradient(circle, rgba(255,244,220,0.9) 0%, rgba(255,244,220,0) 70%)',
            opacity: Number((opacity * mote.twinkle).toFixed(3)),
            transform: `translate3d(${mote.sway.toFixed(1)}px, 0, 0)`,
          }}
        />
      ))}
    </AbsoluteFill>
  );
};
