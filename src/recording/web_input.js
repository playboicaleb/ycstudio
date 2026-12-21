// The web's audio input (src/recording/web_input.rs): the microphone (getUserMedia) at the engine's rate, its frames
// handed to `onFrames` as a mono Float32Array with the input's latency in seconds, from a ScriptProcessorNode (an AudioWorklet would need its own module
// file and a thread-safe ring; this runs on the page's thread, as cpal's web output does). `onFail` is called once
// when the microphone is refused or lost. Returns a stop function.
//
// Phones: an iPhone's microphone without the browser's gain control (which pumps and thins a voice) comes in very low,
// so its frames are raised by PHONE_GAIN and a peak limiter keeps loud singing under CEILING.
const PHONE_GAIN = 4; // +12 dB
const CEILING = 0.89; // -1 dBFS
const RELEASE_SECONDS = 0.15;
const phone = () => /iPhone|iPad|iPod|Android/.test(navigator.userAgent) || (/Mac/.test(navigator.platform) && navigator.maxTouchPoints > 1);

// Returns a function that raises frames in place: at once down to the ceiling at a peak, then slowly back up.
export function makeRaise(rate, gain = PHONE_GAIN) {
  const back = 1 - Math.exp(-1 / (RELEASE_SECONDS * rate));
  let limit = 1;
  return (frames) => {
    for (let i = 0; i < frames.length; i++) {
      const x = frames[i] * gain;
      limit += (1 - limit) * back;
      if (Math.abs(x) * limit > CEILING) limit = CEILING / Math.abs(x);
      frames[i] = x * limit;
    }
    return frames;
  };
}

// iOS plays quieter (and Bluetooth in call quality) while its session records, and can stay so once the microphone
// closes: the session says which it needs. Safari only; `playback` would refuse the microphone.
function session(type) {
  try {
    if (navigator.audioSession) navigator.audioSession.type = type;
  } catch {}
}

// The microphone open now, by its stop function: an older one that closes late leaves the session alone.
let open = null;

export function openMic(rate, onFrames, onFail) {
  let stopped = false;
  open = stop;
  session("play-and-record");
  let ctx = null;
  let stream = null;
  const fail = (err) => {
    if (!stopped) onFail(String(err?.message || err));
    stop();
  };
  const resume = () => ctx && ctx.state !== "running" && ctx.resume().catch(() => {});
  function stop() {
    stopped = true;
    removeEventListener("pointerup", resume, true);
    removeEventListener("touchend", resume, true);
    stream?.getTracks().forEach((t) => t.stop());
    ctx?.close().catch(() => {});
    if (open === stop) {
      open = null;
      session("playback");
    }
  }
  (async () => {
    try {
      if (!navigator.mediaDevices?.getUserMedia) throw new Error("This browser has no microphone input.");
      stream = await navigator.mediaDevices.getUserMedia({
        audio: { echoCancellation: false, noiseSuppression: false, autoGainControl: false, channelCount: 1 },
      });
      if (stopped) return stop();
      const Ctx = window.AudioContext || window.webkitAudioContext;
      ctx = new Ctx({ sampleRate: rate });
      const source = ctx.createMediaStreamSource(stream);
      const node = ctx.createScriptProcessor(1024, 1, 1);
      const mute = ctx.createGain();
      mute.gain.value = 0;
      const raise = phone() ? makeRaise(rate) : (frames) => frames;
      // The microphone's own latency; a browser that does not tell the output's (older Safari) has it added here, as
      // the two only count together. Guesses, for what a calibration then corrects.
      const latency = (stream.getAudioTracks()[0]?.getSettings?.().latency || 0.01) + ("outputLatency" in ctx ? 0 : 0.015);
      node.onaudioprocess = (e) => {
        if (!stopped) onFrames(raise(e.inputBuffer.getChannelData(0)), latency);
      };
      source.connect(node);
      node.connect(mute);
      mute.connect(ctx.destination);
      stream.getAudioTracks()[0]?.addEventListener("ended", () => fail("The microphone stopped."));
      // Safari starts an AudioContext suspended until a tap.
      addEventListener("pointerup", resume, true);
      addEventListener("touchend", resume, true);
      resume();
    } catch (err) {
      fail(err);
    }
  })();
  return stop;
}
