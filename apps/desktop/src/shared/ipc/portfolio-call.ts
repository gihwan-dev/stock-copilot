import type { Result } from "../lib";
import { commands } from "./bindings";
import { settleCall } from "./call";
import { settleHoldingStops } from "./holding-stops-schema";
import { settleAllocation, settlePortfolio } from "./portfolio-schema";
import { wireOutcome, type IpcFailure } from "./schema";
import type {
  AllocationView,
  HoldingStopsView,
  PortfolioView,
} from "./screen-sources";

export const getPortfolio = (): Promise<Result<PortfolioView, IpcFailure>> =>
  settleCall(commands.getPortfolio({ scope: "current" }), (outcome) =>
    settlePortfolio(wireOutcome(outcome)),
  );

export const getAllocation = (): Promise<Result<AllocationView, IpcFailure>> =>
  settleCall(commands.getAllocation({ scope: "current" }), (outcome) =>
    settleAllocation(wireOutcome(outcome)),
  );

export const getHoldingStops = (): Promise<
  Result<HoldingStopsView, IpcFailure>
> =>
  settleCall(commands.getHoldingStops({ scope: "current" }), (outcome) =>
    settleHoldingStops(wireOutcome(outcome)),
  );
