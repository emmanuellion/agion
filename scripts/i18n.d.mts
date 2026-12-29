import type { Plugin } from "vite";

export function textsOf(file: string, code: string): Map<string, string>;
export function translated(): Plugin;
