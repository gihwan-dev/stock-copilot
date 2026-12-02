import {
  parseCoreTicker,
  parseTicker,
  type BrandError,
  type InputValue,
  type Result,
  type Ticker,
} from "../lib";

const asciiTicker = /^[0-9A-Za-z.-]+$/u;
const usTicker = /^[A-Z]{1,5}(?:[.-][A-Z]{1,2})?$/u;

export const parseInputTicker = (
  input: InputValue,
): Result<Ticker, BrandError> => {
  const trimmed = input.trim();
  const typed = asciiTicker.test(trimmed) ? trimmed.toUpperCase() : trimmed;
  const korean = parseTicker(typed);
  return korean.kind === "err" && usTicker.test(typed)
    ? parseCoreTicker(typed)
    : korean;
};
