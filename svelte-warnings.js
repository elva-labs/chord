/** What the source still uses throughout and Svelte 6 will not take. */
const AWAITED = ["class_directive_deprecated", "const_tag_deprecated", "action_deprecated", "event_directive_deprecated"];

/**
 * Which of the compiler's warnings are shown.
 * @param {{ code: string }} warning
 */
export const warningFilter = ({ code }) => !AWAITED.includes(code);
