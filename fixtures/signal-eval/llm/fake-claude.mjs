let input = "";
process.stdin.on("data", (chunk) => {
  input += chunk.toString("utf8");
  if (!input.includes("\n")) return;
  const text = JSON.parse(input.split("\n")[0]).message.content[0].text;
  const answer = text.includes("b5_base_rate_pct")
    ? { adjustment_pp: 3, rationale: "추세", counterargument: "반전", sources: ["data:price"] }
    : text.includes('"veto"')
      ? { veto: "no", reason: "위험 없음" }
      : { p: 28, rationale: "근거 없음", counterargument: "없음", sources: [] };
  const result = { type: "result", result: JSON.stringify(answer), total_cost_usd: 0, usage: {} };
  process.stdout.write(`${JSON.stringify(result)}\n`);
  process.exit(0);
});
