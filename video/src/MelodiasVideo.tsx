import React from 'react';
import {
  AbsoluteFill,
  Audio,
  OffthreadVideo,
  interpolate,
  staticFile,
  useCurrentFrame,
  useVideoConfig,
} from 'remotion';
import {Dust} from './Dust';
import {ScreenShake} from './ScreenShake';

export type MelodiasVideoProps = {
  durationSec: number;
  channel: string;
  particles?: 'both' | 'bokeh' | 'sparks';
  preset?: string;
  zoom?: number;
};

export const MelodiasVideo: React.FC<MelodiasVideoProps> = ({
  channel,
  preset = 'standard',
  zoom = 0.08,
}) => {
  const frame = useCurrentFrame();
  const {fps, durationInFrames} = useVideoConfig();

  const scale = interpolate(
    frame,
    [0, durationInFrames],
    // The 0.08 standard depth keeps the historical 1.10 end scale.
    [1.03, 1.03 + zoom * 0.875],
    {
      extrapolateRight: 'clamp',
    },
  );
  // Cheap Ken Burns drift: the still itself pans while it zooms, so no fixed
  // overlay clips are needed. Pixels at 1080p; the black surround covers the
  // uncovered edges while the scale stays near 1.
  const drift = zoom * 250;
  const [xFrom, xTo, yFrom, yTo] =
    preset === 'driving'
      ? [drift, -drift, drift * 0.3, -drift * 0.3]
      : preset === 'calm'
        ? [0, 0, drift * 0.5, -drift * 0.5]
        : [-drift, drift, 0, 0];
  const x = interpolate(frame, [0, durationInFrames], [xFrom, xTo], {
    extrapolateRight: 'clamp',
  });
  const y = interpolate(frame, [0, durationInFrames], [yFrom, yTo], {
    extrapolateRight: 'clamp',
  });
  const fadeIn = interpolate(frame, [0, fps * 1.5], [0, 1], {
    extrapolateRight: 'clamp',
  });
  const fadeOut = interpolate(
    frame,
    [durationInFrames - fps * 3, durationInFrames],
    [1, 0],
    {extrapolateLeft: 'clamp'},
  );

  return (
    <AbsoluteFill style={{backgroundColor: 'black'}}>
      <AbsoluteFill
        style={{
          transform: `scale(${scale}) translate(${x}px, ${y}px)`,
          filter: 'saturate(1.06) contrast(1.03)',
        }}
      >
        <ScreenShake
          src={staticFile('current/thumbnail.png')}
          intensity="subtle"
          scale={1.03}
          seed={7}
        />
      </AbsoluteFill>

      <Dust
        count={preset === 'driving' ? 44 : preset === 'calm' ? 20 : 32}
      />

      <AbsoluteFill
        style={{
          background:
            'linear-gradient(to top, rgba(0,0,0,0.6), rgba(0,0,0,0) 24%)',
        }}
      />

      <AbsoluteFill style={{mixBlendMode: 'screen', opacity: 0.6}}>
        <OffthreadVideo
          src={staticFile('current/waveform.mp4')}
          muted
          style={{width: '100%', height: '100%', objectFit: 'cover'}}
        />
      </AbsoluteFill>

      {channel ? (
        <div
          style={{
            position: 'absolute',
            right: 56,
            top: 40,
            color: '#f0f6fc',
            opacity: 0.4,
            fontFamily: 'monospace',
            fontSize: 24,
            letterSpacing: 3,
          }}
        >
          {channel}
        </div>
      ) : null}

      <AbsoluteFill
        style={{backgroundColor: 'black', opacity: 1 - Math.min(fadeIn, fadeOut)}}
      />
      <Audio src={staticFile('current/audio.mp3')} />
    </AbsoluteFill>
  );
};
