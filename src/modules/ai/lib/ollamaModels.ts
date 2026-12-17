import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useState } from "react";
import { OLLAMA_DEFAULT_BASE_URL } from "../config";

export type OllamaModel = {
  name: string;
  size: number;
};

const CACHE_MS = 10_000;
const cache = new Map<
  string,
  { expiresAt: number; promise: Promise<OllamaModel[]> }
>();

export async function fetchOllamaModels(
  baseURL = OLLAMA_DEFAULT_BASE_URL,
  force = false,
): Promise<OllamaModel[]> {
  const url = baseURL.trim() || OLLAMA_DEFAULT_BASE_URL;
  const existing = cache.get(url);
  if (!force && existing && existing.expiresAt > Date.now())
    return existing.promise;

  const entry = {
    expiresAt: Date.now() + CACHE_MS,
    promise: invoke<OllamaModel[]>("ollama_list_models", { baseUrl: url }),
  };
  cache.set(url, entry);
  try {
    return await entry.promise;
  } catch (error) {
    if (cache.get(url) === entry) cache.delete(url);
    throw error;
  }
}

export function useOllamaModels(baseURL = OLLAMA_DEFAULT_BASE_URL) {
  const [models, setModels] = useState<OllamaModel[]>([]);
  const [connected, setConnected] = useState(false);
  const [loading, setLoading] = useState(true);

  const refresh = useCallback(async (force = false) => {
    setLoading(true);
    try {
      const next = await fetchOllamaModels(baseURL, force);
      setModels(next);
      setConnected(true);
    } catch {
      setModels([]);
      setConnected(false);
    } finally {
      setLoading(false);
    }
  }, [baseURL]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  return { models, connected, loading, refresh };
}
