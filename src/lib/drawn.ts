/** Whether an element on the page is drawn: neither it nor what it stands
    in is out of layout, as a conversation not in front is with all in it. */
export function isDrawn(element: Element): boolean {
  if (typeof element.checkVisibility === "function") return element.checkVisibility();
  if (!element.isConnected) return false;
  for (let one: Element | null = element; one !== null; one = one.parentElement)
    if (getComputedStyle(one).display === "none") return false;
  return true;
}

/** Tells when an element on the page goes out of layout or comes back to
    it, until what it returns is called, starting from how it stands now. The
    element has a size while it is drawn: one without is never told of. */
export function onDrawn(element: Element, tell: (drawn: boolean) => void): () => void {
  let last = isDrawn(element);
  const observer = new ResizeObserver(() => {
    const drawn = isDrawn(element);
    if (drawn === last) return;
    last = drawn;
    tell(drawn);
  });
  observer.observe(element);
  return () => observer.disconnect();
}
