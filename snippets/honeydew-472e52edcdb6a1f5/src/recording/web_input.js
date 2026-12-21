// The web's audio input (src/recording/web_input.rs): the microphone (getUserMedia) at the engine's rate, its frames
// handed to `onFrames` as a mono Float32Array, from a ScriptProcessorNode (an AudioWorklet would need its own module
// file and a thread-safe ring; this runs on the page's thread, as cpal's web output does). `onFail` is called once
// when the microphone is refused or lost. Returns a stop function.
export function openMic(rate, onFrames, onFail) {
  let stopped = false;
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
      node.onaudioprocess = (e) => {
        if (!stopped) onFrames(e.inputBuffer.getChannelData(0));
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
