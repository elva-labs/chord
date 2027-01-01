/** The doctype and anything before it, which must stay first for the page
    to be laid out as it asks. */
const LEAD = /^(?:﻿)?\s*(?:<!--(?:-?>|(?!-?>)(?:(?!--!?>)[\s\S])*--!?>)\s*)*<!doctype[^>]*>/i;

export const pageLead = (html: string) => LEAD.exec(html)?.[0] ?? "";

export function withPagePrelude(html: string, prefix: string) {
  const lead = pageLead(html);
  return lead + prefix + html.slice(lead.length);
}
