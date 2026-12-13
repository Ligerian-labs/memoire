import { must } from "./scene";

// A quiet, slowly beating chord and short notes at interaction boundaries.
// No context exists until the visitor opts in.
export function setupSound(button: HTMLButtonElement) {
  if (!window.AudioContext) return { travel: () => {}, cue: () => {} };
  const label = must(button, "span:last-child");
  let audio: AudioContext | undefined;
  let volume: GainNode;
  let enabled = false;
  let previous = 0;
  let filter: BiquadFilterNode;
  let sweep: GainNode;

  // A filtered rush of air follows the lens through the iris in either direction.
  function travel(fraction: number) {
    const before = previous;
    previous = fraction;
    if (!enabled || !audio) return;
    const time = audio.currentTime;
    const intensity = Math.exp(-((fraction - 0.46) ** 2) / 0.022);
    sweep.gain.setTargetAtTime(intensity * 0.11, time, 0.095);
    filter.frequency.setTargetAtTime(130 + 1600 * intensity, time, 0.11);
    if (before < 0.73 && fraction >= 0.73 && fraction < 0.95) {
      note(440, 0.037, 1.5);
      note(659.25, 0.025, 1.9);
      note(880, 0.016, 2.4);
    }
  }

  function note(frequency: number, level: number, duration?: number) {
    if (!audio) return;
    const oscillator = audio.createOscillator();
    const gain = audio.createGain();
    const now = audio.currentTime;
    oscillator.frequency.value = frequency;
    oscillator.connect(gain).connect(volume);
    gain.gain.setValueAtTime(0, now);
    gain.gain.linearRampToValueAtTime(level, now + 0.04);
    oscillator.start();
    if (duration) {
      gain.gain.exponentialRampToValueAtTime(0.0001, now + duration);
      oscillator.stop(now + duration);
    }
  }

  // Keep the mute control reachable after scrolling past the first scene.
  const slot = must(document, ".hero-foot");
  const observer = new IntersectionObserver(([entry]) => {
    button.classList.toggle("floating", !entry?.isIntersecting);
  });
  observer.observe(slot);
  button.hidden = false;
  button.addEventListener("click", async () => {
    try {
      if (!audio) {
        audio = new AudioContext();
        volume = audio.createGain();
        volume.gain.value = 0;
        volume.connect(audio.destination);
        const noise = audio.createBuffer(1, audio.sampleRate * 2, audio.sampleRate);
        const data = noise.getChannelData(0);
        for (let i = 0; i < data.length; i++) data[i] = 2 * Math.random() - 1;
        const wind = audio.createBufferSource();
        wind.buffer = noise;
        wind.loop = true;
        filter = audio.createBiquadFilter();
        filter.type = "bandpass";
        sweep = audio.createGain();
        sweep.gain.value = 0;
        wind.connect(filter).connect(sweep).connect(volume);
        wind.start();
        for (const frequency of [110, 110.23, 164.81, 220.1, 277.18]) note(frequency, 0.024);
      }
      enabled = !enabled;
      volume.gain.setTargetAtTime(enabled ? 1 : 0, audio.currentTime, 0.14);
      if (enabled) {
        await audio.resume();
        travel(previous);
        note(554.37, 0.042, 2.2);
      } else {
        window.setTimeout(() => {
          if (!enabled) void audio?.suspend();
        }, 900);
      }
      label.textContent = enabled ? "Sound on" : "Sound off";
      button.setAttribute("aria-pressed", String(enabled));
    } catch {
      enabled = false;
      button.hidden = true;
      void audio?.close();
    }
  });
  document.addEventListener("visibilitychange", () => {
    if (!enabled || !audio) return;
    if (document.hidden) void audio.suspend();
    else void audio.resume();
  });
  document.addEventListener("click", (event) => {
    if (!enabled || !(event.target instanceof Element) || button.contains(event.target)) return;
    if (event.target.closest("a, button, summary, #model")) note(659.25, 0.035, 0.65);
  });
  const message = must<HTMLInputElement>(document, "#message");
  const scale = [330, 370, 440, 494, 554, 659, 740, 880];
  message.addEventListener("input", () => {
    if (enabled) note(scale[message.value.length % scale.length]!, 0.025, 0.57);
  });
  function cue(operation: string) {
    if (!enabled || document.hidden) return;
    if (operation === "probe" || operation === "retry") note(220, 0.024, 0.28);
    if (operation === "write") note(440, 0.03, 1.1);
    if (operation === "read") note(659.25, 0.03, 1.1);
    if (operation === "done") {
      note(554.37, 0.026, 1.4);
      note(880, 0.018, 1.8);
    }
  }
  return { travel, cue };
}
