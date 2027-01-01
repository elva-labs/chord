import { test, type Page, type Locator } from "@playwright/test";
import { readFileSync, writeFileSync, linkSync, copyFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { join } from "node:path";

export function scene(name: string, play: (film: Film) => Promise<void>) {
  test(name, async ({ page, context }, info) => {
    const stage = await context.browser()!.newPage({ deviceScaleFactor: 830 / 1100 });
    await stage.setViewportSize({ width: 1100, height: 690 });
    await stage.setContent(readFileSync("scripts/record/frame.html", "utf8"));
    const film = new Film(page, stage, info.outputPath("."));
    try {
      await play(film);
      await film.finish(name);
    } finally {
      await stage.context().close();
      await film.phone?.context().close();
    }
  });
}

// Holds use 80 ms ticks. Motion runs at 25 fps. Repeating stills means rendering and
// compilation time never change the playback speed.
export class Film {
  private n = 0;
  private x = 660;
  private y = 410;
  phone?: Page;
  key = "";
  constructor(
    public page: Page,
    private stage: Page,
    private dir: string,
  ) {}
  id = (name: string) => this.page.getByTestId(name);
  agent = (script: string) => this.page.evaluate(`(() => {const f=window.__integrated; ${script}})()`);
  async render(radius = 0) {
    const shot = async (p: Page) => {
      const visible = await p.locator("body").innerText();
      const placeholder = visible.match(/\bfake\b|\bsession 2\b|Worked for 1s\b|sample-only-42/i);
      if (placeholder) throw Error("Check visible text: " + placeholder[0]);
      return "data:image/png;base64," + (await p.screenshot({ caret: "hide" })).toString("base64");
    };
    const desktop = await shot(this.page);
    const mobile = this.phone && (await shot(this.phone));
    await this.stage.evaluate(
      async ({ desktop, mobile, x, y, radius, key }) => {
        document.body.classList.toggle("paired", !!mobile);
        const mouse = document.querySelector<SVGElement>("#mouse")!;
        mouse.style.left = x + 20 + "px";
        mouse.style.top = y + 20 + "px";
        mouse.querySelector("circle")!.setAttribute("r", String(radius));
        document.querySelector("kbd")!.textContent = key;
        for (const [index, url] of [desktop, mobile].entries())
          if (url) {
            document.images[index].src = url;
            await document.images[index].decode();
          }
      },
      { desktop, mobile, x: this.x, y: this.y, radius, key: this.key },
    );
    return this.stage.screenshot();
  }
  // The native browser surface sits inside the window, below the pointer.
  async overlay(tab: Page, rect: { x: number; y: number; width: number; height: number }) {
    const src = "data:image/png;base64," + (await tab.screenshot()).toString("base64");
    await this.stage.evaluate(
      async ({ src, rect }) => {
        const image = document.querySelector<HTMLImageElement>("#native") ?? new Image();
        image.id = "native";
        image.style.cssText = `left:${rect.x}px;top:${rect.y}px;width:${rect.width}px;height:${rect.height}px`;
        image.src = src;
        await image.decode();
        document.querySelector(".win")!.append(image);
      },
      { src, rect },
    );
  }
  private view = { x: 0, y: 0, zoom: 1 };

  // Coordinates are CSS pixels inside the desktop. Clamp the crop to the
  // composition and interpolate the transform so a focus point stays put.
  async focus(x = 530, y = 325, zoom = 1, frames = 16) {
    const crop = (point: number, size: number) =>
      Math.min(0, Math.max(size * (1 - zoom), size / 2 - (point + 20) * zoom));
    const from = this.view;
    const to = { x: crop(x, 1100), y: crop(y, 690), zoom };
    await this.render();
    for (let i = 1; i <= frames; i++) {
      const t = (1 - Math.cos((Math.PI * i) / frames)) / 2;
      const mix = (a: number, b: number) => a + (b - a) * t;
      this.view = { x: mix(from.x, to.x), y: mix(from.y, to.y), zoom: mix(from.zoom, zoom) };
      await this.stage.evaluate(({ x, y, zoom }) => {
        document.body.style.transformOrigin = "0 0";
        document.body.style.transform = `translate(${x}px,${y}px) scale(${zoom})`;
        const key = document.querySelector("kbd")!;
        key.style.transformOrigin = "0 0";
        key.style.transform = `translate(${(505 - x) / zoom - 505}px,${(575 - y) / zoom - 575}px) scale(${1 / zoom})`;
      }, this.view);
      if (frames > 1) this.save(await this.stage.screenshot(), 1);
    }
  }
  async hold(ticks: number, radius = 0) {
    this.save(await this.render(radius), Math.round(2 * ticks));
  }
  private save(buffer: Buffer, frames: number) {
    const file = join(this.dir, this.n++ + ".png");
    writeFileSync(file, buffer);
    for (let i = 1; i < frames; i++) linkSync(file, join(this.dir, this.n++ + ".png"));
  }
  async move(x: number, y: number, frames = 7) {
    frames *= 2;
    const a = this.x,
      b = this.y;
    for (let i = 1; i <= frames; i++) {
      const t = (1 - Math.cos((Math.PI * i) / frames)) / 2;
      this.x = a + (x - a) * t;
      this.y = b + (y - b) * t;
      await this.page.mouse.move(this.x, this.y);
      await this.hold(0.5);
    }
  }
  async click(target: Locator, button: "left" | "right" = "left") {
    await target.waitFor();
    const box = (await target.boundingBox())!;
    await this.move(box.x + box.width / 2, box.y + box.height / 2);
    await this.hold(1, 10);
    await target.click({ button });
    await this.hold(1, 19);
  }
  async type(value: string) {
    for (const c of value) {
      await this.page.keyboard.insertText(c);
      await this.hold(c === " " ? 2 : 1);
    }
  }
  async finish(name: string) {
    const file = "docs/" + name;
    if (name.endsWith(".png")) {
      await this.page.evaluate(async () =>
        Promise.all(
          document
            .getAnimations()
            .filter((a) => a.effect?.getTiming().iterations !== Infinity)
            .map((a) => a.finished.catch(() => {})),
        ),
      );
      return writeFileSync(file, await this.render());
    }
    if (this.view.zoom !== 1) {
      await this.hold(8);
      await this.focus();
    }
    await this.hold(Math.max(19, (150 - this.n) / 2));
    if (this.n > (["a-team-with-gates", "agent-uses-the-app"].includes(name) ? 350 : 300))
      throw Error("Too long: " + this.n);
    const gif = file + ".gif";
    const ff = (...args: string[]) =>
      execFileSync(process.env.FFMPEG || "ffmpeg", ["-loglevel", "error", "-y", ...args]);
    ff(
      "-framerate",
      "25",
      "-i",
      join(this.dir, "%d.png"),
      "-filter_complex",
      `split[a][b];[a]palettegen=max_colors=${["tools-show", "tools-present", "fork", "answer-from-the-phone"].includes(name) ? 96 : 256}[p];[b][p]paletteuse=dither=none`,
      "-loop",
      "0",
      gif,
    );
    console.log(name, (this.n * 4) / 100, "seconds");
    const out = process.env.RECORDINGS;
    if (out) {
      copyFileSync(gif, join(out, name + ".gif"));
      ff(
        "-i",
        gif,
        "-vf",
        `select='not(mod(n,${Math.floor((this.n - 1) / 9)}))',scale=440:276,tile=2x5`,
        "-frames:v",
        "1",
        join(out, name + ".png"),
      );
    }
  }
}
