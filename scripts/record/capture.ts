import { test, type Page, type Locator } from "@playwright/test";
import { readFileSync, writeFileSync, linkSync, copyFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { join } from "node:path";

export function scene(name: string, play: (film: Film) => Promise<void>) {
  test(name, async ({ page, context }, info) => {
    const stage = await context.newPage();
    await stage.setViewportSize({ width: 1100, height: 690 });
    await stage.setContent(readFileSync("scripts/record/frame.html", "utf8"));
    const film = new Film(page, stage, info.outputPath("."));
    try {
      await play(film);
      await film.finish(name);
    } finally {
      await film.phone?.context().close();
    }
  });
}

// One frame lasts 80 ms. A hold repeats a single capture, so rendering and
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
  async hold(frames: number, radius = 0) {
    const file = join(this.dir, this.n++ + ".png");
    writeFileSync(file, await this.render(radius));
    for (let i = 1; i < frames; i++) linkSync(file, join(this.dir, this.n++ + ".png"));
  }
  async move(x: number, y: number, frames = 7) {
    const a = this.x,
      b = this.y;
    for (let i = 1; i <= frames; i++) {
      const t = (1 - Math.cos((Math.PI * i) / frames)) / 2;
      this.x = a + (x - a) * t;
      this.y = b + (y - b) * t;
      await this.page.mouse.move(this.x, this.y);
      await this.hold(1);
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
    await this.hold(Math.max(19, 75 - this.n));
    if (this.n > 150) throw Error("Too long: " + this.n);
    const gif = file + ".gif";
    const ff = (...args: string[]) =>
      execFileSync(process.env.FFMPEG || "ffmpeg", ["-loglevel", "error", "-y", ...args]);
    ff(
      "-framerate",
      "25/2",
      "-i",
      join(this.dir, "%d.png"),
      "-filter_complex",
      "split[a][b];[a]palettegen[p];[b][p]paletteuse=dither=none",
      "-loop",
      "0",
      gif,
    );
    console.log(name, (this.n * 8) / 100, "seconds");
    const out = process.env.RECORDINGS;
    if (out) {
      copyFileSync(gif, join(out, name + ".gif"));
      ff(
        "-i",
        gif,
        "-vf",
        `select='not(mod(n,${Math.floor((this.n - 1) / 9)}))',scale=440:-1,tile=2x5`,
        "-frames:v",
        "1",
        join(out, name + ".png"),
      );
    }
  }
}
