// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { api } from "../../lib/api";
import { LivePanel } from "./LivePanel";

vi.mock("../../lib/api", () => ({ api: { livePage: vi.fn() }, errorMessage: String }));

afterEach(cleanup);

test("a site that stopped says so in place of a blank page, and comes back once started again", async () => {
  const site = "http://localhost:1420/";
  const panel = (running: boolean, changes: string) => (
    <LivePanel
      pages={[site]}
      page={site}
      onPage={() => {}}
      sessionId="a"
      changes={changes}
      running={running}
      onClose={() => {}}
    />
  );
  vi.mocked(api.livePage).mockResolvedValue(site);
  const { rerender } = render(panel(true, "1"));
  await screen.findByTitle(`Aperçu de ${site}`);

  vi.mocked(api.livePage).mockRejectedValue("Ce site ne tourne plus");
  rerender(panel(false, "1"));
  expect((await screen.findByRole("alert")).textContent).toBe("Ce site ne tourne plus");
  expect(screen.queryByTitle(`Aperçu de ${site}`)).toBeNull();

  vi.mocked(api.livePage).mockResolvedValue(site);
  rerender(panel(true, "2"));
  await screen.findByTitle(`Aperçu de ${site}`);
  expect(screen.queryByRole("alert")).toBeNull();
});
