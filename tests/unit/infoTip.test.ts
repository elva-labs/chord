import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/svelte";
import InfoTip from "$lib/components/InfoTip.svelte";

describe("InfoTip", () => {
  it("renders an accessible keyboard-reachable button with an inline SVG icon", () => {
    render(InfoTip, {
      text: "A remote lets your machines match this project.",
      label: "Why this project cannot sync",
      testid: "why-tip",
    });
    const button = screen.getByTestId("why-tip");
    expect(button.tagName).toBe("BUTTON");
    expect(button).toHaveAttribute("type", "button");
    expect(button).toHaveAttribute("aria-label", "Why this project cannot sync");
    expect(button).not.toHaveAttribute("tabindex", "-1");
    expect(button.textContent?.trim()).toBe("");
    const svg = button.querySelector("svg");
    expect(svg).not.toBeNull();
    expect(svg).toHaveAttribute("aria-hidden", "true");
    expect(svg?.querySelector("circle")).not.toBeNull();
    expect(screen.queryByRole("tooltip")).toBeNull();
  });

  it("opens on hover, closes on Escape while hovered, and closes on leave", async () => {
    render(InfoTip, { text: "Encrypted on this machine.", testid: "enc-tip" });
    const button = screen.getByTestId("enc-tip");
    await fireEvent.mouseEnter(button);
    const tip = screen.getByRole("tooltip");
    expect(tip).toHaveTextContent("Encrypted on this machine.");
    expect(button).toHaveAttribute("aria-describedby", tip.id);
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("tooltip")).toBeNull();
    expect(button).not.toHaveAttribute("aria-describedby");
    await fireEvent.mouseLeave(button);
    await fireEvent.mouseEnter(button);
    expect(screen.getByRole("tooltip")).toHaveTextContent("Encrypted on this machine.");
    await fireEvent.mouseLeave(button);
    expect(screen.queryByRole("tooltip")).toBeNull();
    expect(button).not.toHaveAttribute("aria-describedby");
  });

  it("opens on keyboard focus, closes on Escape, toggles cleanly, and closes on blur", async () => {
    render(InfoTip, { text: "Sessions and notes.", testid: "focus-tip" });
    const button = screen.getByTestId("focus-tip");
    await fireEvent.focus(button);
    expect(screen.getByRole("tooltip")).toHaveTextContent("Sessions and notes.");
    await fireEvent.keyDown(button, { key: "Escape" });
    expect(screen.queryByRole("tooltip")).toBeNull();
    await fireEvent.click(button);
    expect(screen.getByRole("tooltip")).toBeInTheDocument();
    await fireEvent.blur(button);
    expect(screen.queryByRole("tooltip")).toBeNull();
  });

  it("stops click propagation so parent rows do not fire", async () => {
    const parentClick = vi.fn();
    const { container } = render(InfoTip, { text: "Details.", testid: "click-tip" });
    container.addEventListener("click", parentClick);
    await fireEvent.click(screen.getByTestId("click-tip"));
    expect(parentClick).not.toHaveBeenCalled();
    expect(screen.getByRole("tooltip")).toHaveTextContent("Details.");
  });
});
