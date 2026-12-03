import React from 'react';
import {AbsoluteFill, staticFile, useCurrentFrame} from 'remotion';
import {ScreenShake, type ShakeIntensity} from './ScreenShake';

export type ScreenShakeDemoProps = {
  /** Static JPG under `video/public/` (or any URL `<Img>` accepts). */
  src?: string;
};

const SEGMENTS: {intensity: ShakeIntensity; label: string}[] = [
  {intensity: 'subtle', label: 'subtle · ambient vibration'},
  {intensity: 'medium', label: 'medium · action shake'},
  {intensity: 'heavy', label: 'heavy · impact shake'},
];

export const SEGMENT_FRAMES = 180;

export const ScreenShakeDemo: React.FC<ScreenShakeDemoProps> = ({
  src = 'current/thumbnail.png',
}) => {
  const frame = useCurrentFrame();
  // Props arrive as raw strings, so resolve public/ paths here: `staticFile`
  // must run in code, a plain relative string 404s in the render server.
  const resolved =
    src.startsWith('http') || src.startsWith('data:')
      ? src
      : staticFile(src.replace(/^\/+/, ''));
  const index = Math.min(
    Math.floor(frame / SEGMENT_FRAMES),
    SEGMENTS.length - 1,
  );
  const segment = SEGMENTS[index];

  return (
    <AbsoluteFill>
      <ScreenShake
        key={segment.intensity}
        src={resolved}
        intensity={segment.intensity}
        delay={index * SEGMENT_FRAMES}
        duration={SEGMENT_FRAMES}
        seed={7}
      />
      <div
        style={{
          position: 'absolute',
          left: 72,
          bottom: 64,
          color: '#f0f6fc',
          opacity: 0.75,
          fontFamily: 'monospace',
          fontSize: 30,
          letterSpacing: 4,
        }}
      >
        {segment.label}
      </div>
    </AbsoluteFill>
  );
};
