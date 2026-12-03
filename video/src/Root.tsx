import {Composition} from 'remotion';
import {MelodiasVideo} from './MelodiasVideo';
import {ParallaxDemo, SEGMENT_FRAMES as PARALLAX_SEGMENT_FRAMES, type ParallaxDemoProps} from './ParallaxDemo';
import {SEGMENT_FRAMES, ScreenShakeDemo} from './ScreenShakeDemo';

export const RemotionRoot = () => {
  return (
    <>
      <Composition
        id="MelodiasVideo"
        component={MelodiasVideo}
        durationInFrames={30 * 210}
        fps={30}
        width={1920}
        height={1080}
        defaultProps={{
          durationSec: 210,
          channel: 'melodias8bit',
          particles: 'both',
          zoom: 0.08,
        }}
        calculateMetadata={({props}) => ({
          durationInFrames: Math.max(1, Math.round(props.durationSec * 30)),
        })}
      />
      <Composition
        id="ScreenShakeDemo"
        component={ScreenShakeDemo}
        durationInFrames={SEGMENT_FRAMES * 3}
        fps={30}
        width={1920}
        height={1080}
        defaultProps={{}}
      />
      <Composition
        id="ParallaxDemo"
        component={ParallaxDemo}
        durationInFrames={PARALLAX_SEGMENT_FRAMES * 5}
        fps={30}
        width={1920}
        height={1080}
        defaultProps={{
          src: 'current/thumbnail.png',
          durationSec: 60,
          cycles: 4,
        }}
        calculateMetadata={({props}: {props: ParallaxDemoProps}) => ({
          durationInFrames:
            props.move != null
              ? Math.max(1, Math.round((props.durationSec ?? 60) * 30))
              : PARALLAX_SEGMENT_FRAMES * 5,
        })}
      />
    </>
  );
};
