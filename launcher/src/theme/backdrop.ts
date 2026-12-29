// The picture behind the window for the look Glass. Each one is an element of its own, so that a new one fades in over
// the one before once it is decoded, and nothing flashes or stutters.

export interface Picture {
  /** Tells it from the others. */
  key: string;
  /** Undefined while there is nothing to show yet: the one before stays. */
  src: string | undefined;
  /** The part that stays in view, in percent. */
  at: readonly number[];
  /** A small copy, shown out of focus until the whole one is there. */
  soft?: boolean;
}

/** Longer than the fade in styles/glass.css. */
const FADED = 900;

let layer: HTMLElement | undefined;
let wanted = "";

function layerNow(): HTMLElement {
  if (!layer) {
    layer = document.createElement("div");
    layer.className = "backdrop";
    layer.setAttribute("aria-hidden", "true");
    document.body.prepend(layer);
  }
  return layer;
}

export function showPicture({ key, src, at, soft = false }: Picture): void {
  if (src === undefined || key === wanted) return;
  wanted = key;
  const image = new Image();
  image.alt = "";
  image.className = soft ? "soft" : "";
  image.style.objectPosition = `${at[0]}% ${at[1]}%`;
  image.src = src;
  const into = layerNow();
  void image.decode().then(
    () => {
      if (key !== wanted) return;
      const old = [...into.children];
      if (!old.length) image.classList.add("first");
      into.append(image);
      setTimeout(() => old.forEach((one) => one.remove()), FADED);
    },
    () => void (key === wanted && (wanted = "")),
  );
}
