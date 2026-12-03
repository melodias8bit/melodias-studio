import React from 'react';
import {
  AbsoluteFill,
  Audio,
  Loop,
  OffthreadVideo,
  staticFile,
  useCurrentFrame,
  useVideoConfig,
} from 'remotion';
import {ParallaxCamera, type CameraMove} from './ParallaxCamera';

export type ParallaxDemoProps = {
  /** Static JPG under `video/public/` (or any URL `<Img>` accepts). */
  src?: string;
  /** Single move to showcase. Defaults to the full tour of every move. */
  move?: CameraMove;
  /** Demo length in seconds for a single `move`. Defaults to 60. */
  durationSec?: number;
  /** Forth-and-back cycles for a single `move`. Defaults to 4. */
  cycles?: number;
  /** Global motion multiplier for a single `move`. Defaults to 1. */
  intensity?: number;
  /** Classic particle overlay on top. Defaults to none. */
  overlay?: 'none' | 'bokeh' | 'sparks' | 'birds';
  /** Audio under `video/public/` mixed over the demo. Defaults to none. */
  audio?: string;
};

const SEGMENTS: {move: CameraMove; label: string}[] = [
  {move: 'push-in', label: 'push-in · into the scene'},
  {move: 'pull-out', label: 'pull-out · reveal'},
  {move: 'orbit', label: 'orbit · around the subject'},
  {move: 'dolly', label: 'dolly · lateral sweep'},
  {move: 'float', label: 'float · weightless drift'},
];

export const SEGMENT_FRAMES = 144;

const resolveSrc = (src: string) =>
  src.startsWith('http') || src.startsWith('data:')
    ? src
    : staticFile(src.replace(/^\/+/, ''));

export const ParallaxDemo: React.FC<ParallaxDemoProps> = ({
  src = 'current/thumbnail.png',
  move,
  durationSec = 60,
  cycles = 4,
  intensity = 1,
  overlay = 'none',
  audio,
}) => {
  const frame = useCurrentFrame();
  const {fps} = useVideoConfig();
  const resolved = resolveSrc(src);

  if (move) {
    const total = Math.max(1, Math.round(durationSec * 30));
    return (
      <AbsoluteFill style={{backgroundColor: 'black'}}>
        <ParallaxCamera
          src={resolved}
          move={move}
          duration={total}
          loop
          cycles={cycles}
          intensity={intensity}
          seed={11}
        />
        {overlay !== 'none' ? (
          <AbsoluteFill style={{mixBlendMode: 'screen', opacity: 0.45}}>
            <Loop
              durationInFrames={Math.round(
                (overlay === 'sparks' ? 49.47 : overlay === 'bokeh' ? 45.42 : 10.73) * fps,
              )}
            >
              <OffthreadVideo
                src={staticFile(
                  overlay === 'birds'
                    ? 'overlays/birds.mp4'
                    : `overlays/particles-${overlay}.mp4`,
                )}
                muted
                style={{width: '100%', height: '100%', objectFit: 'cover'}}
              />
            </Loop>
          </AbsoluteFill>
        ) : null}
        {audio ? <Audio src={resolveSrc(audio)} /> : null}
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
          {move} · loop
        </div>
      </AbsoluteFill>
    );
  }

  const index = Math.min(
    Math.floor(frame / SEGMENT_FRAMES),
    SEGMENTS.length - 1,
  );
  const segment = SEGMENTS[index];

  return (
    <AbsoluteFill>
      <ParallaxCamera
        key={segment.move}
        src={resolved}
        move={segment.move}
        delay={index * SEGMENT_FRAMES}
        duration={SEGMENT_FRAMES}
        seed={11}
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
