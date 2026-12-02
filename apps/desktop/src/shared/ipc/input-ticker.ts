import {
  parseCoreTicker,
  parseTicker,
  type BrandError,
  type InputValue,
  type Result,
  type Ticker,
} from "../lib";

const usTicker = /^[A-Z]{1,5}(?:[.-][A-Z]{1,2})?$/u;

export const parseInputTicker = (
  input: InputValue,
): Result<Ticker, BrandError> => {
  const typed = input.trim().toUpperCase();
  const korean = parseTicker(typed);
  return korean.kind === "err" && usTicker.test(typed)
    ? parseCoreTicker(typed)
    : korean;
};
