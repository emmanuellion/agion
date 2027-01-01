import { useEffect, useState } from "react";
import { api } from "../lib/api";
import type { ApiProbe, ApiProfile } from "../lib/types";

/** The lists of the last time, kept between two starts. */
const STORAGE = "agion-models-4";
const storageKey = (profile: ApiProfile) => `${profile.id} ${profile.base_url}`;

function stored(): Record<string, ApiProbe> {
  try {
    return JSON.parse(localStorage.getItem(STORAGE) ?? "{}");
  } catch {
    return {};
  }
}

function store(profile: ApiProfile, probe: ApiProbe, profiles: ApiProfile[]) {
  const known = { ...stored(), [storageKey(profile)]: probe };
  // Connections since removed go.
  const kept = profiles.map(storageKey).filter((key) => known[key]);
  try {
    localStorage.setItem(
      STORAGE,
      JSON.stringify(Object.fromEntries(kept.map((key) => [key, known[key]]))),
    );
  } catch {
    /* storage can be unavailable */
  }
}

const REFRESHED = "agion:models-refreshed";

/** A list the user refreshed in the settings, for the selector of the input box. */
export function shareModels(profile: ApiProfile, probe: ApiProbe) {
  window.dispatchEvent(new CustomEvent(REFRESHED, { detail: { profile, probe } }));
}

/**
 * Models each API profile can use, asked from the service itself. Until it
 * answers, or when it cannot be reached, those it gave the last time.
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
    const known = stored();
    setCatalogs(
      Object.fromEntries(
        profiles
          .filter((profile) => known[storageKey(profile)])
          .map((profile) => [profile.id, known[storageKey(profile)]]),
      ),
    );
    for (const profile of profiles) {
      if (!profile.base_url) continue;
      api
        .testApiConnection(profile)
        .then((probe) => {
          if (cancelled) return;
          store(profile, probe, profiles);
          setCatalogs((previous) => ({ ...previous, [profile.id]: probe }));
        })
        .catch(() => undefined);
    }
    const refreshed = (event: Event) => {
      const { profile, probe } = (event as CustomEvent<{ profile: ApiProfile; probe: ApiProbe }>)
        .detail;
      // The settings may hold a connection, or an address, not saved yet.
      if (!profiles.some((item) => storageKey(item) === storageKey(profile))) return;
      store(profile, probe, profiles);
      setCatalogs((previous) => ({ ...previous, [profile.id]: probe }));
    };
    window.addEventListener(REFRESHED, refreshed);
    return () => {
      cancelled = true;
      window.removeEventListener(REFRESHED, refreshed);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [signature]);

  return catalogs;
}
