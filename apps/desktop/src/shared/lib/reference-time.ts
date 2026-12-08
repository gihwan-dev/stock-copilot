import { createContext, use } from "react";
import type { Timestamp } from "./brand";

const Context = createContext<Timestamp | undefined>(undefined);

export const useReferenceTimestamp = (): Timestamp | undefined => use(Context);

export const referenceTimestampScope = {
  Context,
  Provider: Context,
  useReferenceTimestamp,
} as const;
