import { useEffect } from "react";
export const useSignalCardRequests = (): void => {
  useEffect((): (() => void) => {
    const show = (): void => undefined;
    document.addEventListener("show-signals", show);
    return (): void => {
      document.removeEventListener("show-signals", show);
    };
  }, []);
};
