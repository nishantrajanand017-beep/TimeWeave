import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import { afterEach } from "vitest";

afterEach(() => {
  cleanup();
});

// jsdom has no object URLs; screenshots are shown through them.
Object.assign(URL, {
  createObjectURL: () => "blob:fixture",
  revokeObjectURL: () => undefined,
});
