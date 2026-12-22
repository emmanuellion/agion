import { useEffect, useState } from "react";
import { api } from "../lib/api";
import type { ApiProbe, ApiProfile } from "../lib/types";

/**
 * Models each API profile can use, asked from the service itself.
 * A profile whose service cannot be reached is simply absent from the result.
 */
export function useApiModels(profiles: ApiProfile[]): Record<string, ApiProbe> {
  const [catalogs, setCatalogs] = useState<Record<string, ApiProbe>>({});
  // Only the connection matters: renaming a profile must not query again.
  const signature = profiles
    .map((profile) =>
      JSON.stringify([profile.id, profile.base_url, profile.api_key, profile.headers]),
    )
    .join("\n");

  useEffect(() => {
    let cancelled = false;
    // Models of a service the profiles no longer point to must not stay offered.
    setCatalogs({});
    for (const profile of profiles) {
      if (!profile.base_url) continue;
      api
        .testApiConnection(profile)
        .then((probe) => {
          if (!cancelled) setCatalogs((previous) => ({ ...previous, [profile.id]: probe }));
        })
        .catch(() => undefined);
    }
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [signature]);

  return catalogs;
}
