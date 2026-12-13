import { must } from "./scene";

// A quiet, slowly beating chord and short notes at interaction boundaries.
// No context exists until the visitor opts in.
export function setupSound(button: HTMLButtonElement) {
  if (!window.AudioContext) return;
  const label = must(button, "span:last-child");
  let audio: AudioContext | undefined;
  let volume: GainNode;
  let enabled = false;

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
        for (const frequency of [110, 110.23, 164.81, 220.1, 277.18]) note(frequency, 0.024);
      }
      enabled = !enabled;
      volume.gain.setTargetAtTime(enabled ? 1 : 0, audio.currentTime, 0.14);
      if (enabled) {
        await audio.resume();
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
}
