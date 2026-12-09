import assert from "node:assert/strict";
import test from "node:test";
import { expect } from "@playwright/test";
import {
  inspectPage,
  sizes,
  themes,
  withAuditServer,
} from "../../../harness/screen-audit/run.mjs";

const settleFonts = async (page) => {
  await page.waitForFunction(() => globalThis.auditState !== undefined, null, {
    timeout: 15000,
  });
  const state = await page.evaluate(() => globalThis.auditState);
  assert.equal(state, "ready", `auditState=${String(state)}`);
  await page.evaluate(() => globalThis.document.fonts.ready);
  await page.evaluate(
    () =>
      new Promise((done) =>
        globalThis.requestAnimationFrame(() =>
          globalThis.requestAnimationFrame(done),
        ),
      ),
  );
};

const openMinimum = async ({ browser, url }, scenario, theme) => {
  const context = await browser.newContext({
    viewport: sizes.minimum,
    colorScheme: theme,
    locale: "ko-KR",
    timezoneId: "Asia/Seoul",
    reducedMotion: "reduce",
  });
  await context.route("**/*", (route) =>
    new URL(route.request().url()).origin === new URL(url).origin
      ? route.continue()
      : route.abort(),
  );
  const page = await context.newPage();
  page.setDefaultTimeout(15000);
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.goto(`${url}?s=${encodeURIComponent(scenario)}`);
  await settleFonts(page);
  return { context, page, errors };
};

const assertNoWindowFillIssues = async (page, errors, label) => {
  const findings = await inspectPage(page);
  assert.deepEqual(findings, [], `${label}: ${JSON.stringify(findings)}`);
  assert.deepEqual(errors, [], `${label} page errors: ${errors.join("; ")}`);
};

const checkComparisonLayout = async (page) => {
  const candidates = page.locator("#candidates");
  await expect(candidates).toBeVisible();
  await expect(
    candidates.getByText("주목할 새 후보", { exact: true }),
  ).toBeVisible();
  await expect(
    candidates.getByRole("heading", { name: "주목할 새 후보" }),
  ).toHaveCount(0);
  const focus = candidates.locator('[data-context-label="주목할 새 후보"]');
  await expect(focus.getByText("교체 검토", { exact: true })).toHaveCount(2);
  const summary = candidates.getByRole("button", {
    name: "AI 요약 보기 삼성바이오로직스우선주",
    exact: true,
  });
  await summary.click();
  await expect(
    candidates.getByText(/연결 재무와 수주 잔고를 기준으로/u),
  ).toBeVisible();
  await summary.click();
  const table = candidates.locator("table").first();
  await expect(table).toBeVisible();

  const inspectTable = (tableIndex) =>
    page.evaluate((index) => {
      const panel = globalThis.document.querySelector("#candidates");
      const panelRect = panel.getBoundingClientRect();
      const grid = panel.querySelectorAll("table")[index];
      const rows = [...grid.querySelectorAll("tbody tr")];
      const rowChecks = rows.map((row) => {
        const cells = [...row.children];
        const cellRects = cells.map((cell) => {
          const rect = cell.getBoundingClientRect();
          return {
            left: rect.left,
            right: rect.right,
            top: rect.top,
            bottom: rect.bottom,
            width: rect.width,
            height: rect.height,
          };
        });
        const overlaps = [];
        for (
          let cellIndex = 0;
          cellIndex + 1 < cellRects.length;
          cellIndex += 1
        ) {
          if (cellRects[cellIndex].right > cellRects[cellIndex + 1].left + 1) {
            overlaps.push({
              index: cellIndex,
              leftCellRight: cellRects[cellIndex].right,
              rightCellLeft: cellRects[cellIndex + 1].left,
            });
          }
        }
        const button = row.querySelector("button");
        const buttonRect = button?.getBoundingClientRect() ?? null;
        return {
          text: (row.textContent ?? "").slice(0, 80),
          cellCount: cells.length,
          zeroSizedCells: cellRects.filter(
            (rect) => rect.width <= 0 || rect.height <= 0,
          ).length,
          overlaps,
          rowRight: row.getBoundingClientRect().right,
          buttonRect:
            buttonRect === null
              ? null
              : {
                  left: buttonRect.left,
                  right: buttonRect.right,
                  width: buttonRect.width,
                  height: buttonRect.height,
                },
        };
      });
      return {
        panelRight: panelRect.right,
        viewportWidth: globalThis.innerWidth,
        tableRight: grid.getBoundingClientRect().right,
        rowCount: rows.length,
        hasDotGlyph: (panel.textContent ?? "").includes("●"),
        rowChecks,
      };
    }, tableIndex);

  const assertTableMetrics = (metrics, expectedRows) => {
    assert.equal(metrics.hasDotGlyph, false, JSON.stringify(metrics));
    assert.equal(metrics.rowCount, expectedRows, JSON.stringify(metrics));
    for (const row of metrics.rowChecks) {
      assert.equal(row.cellCount, 7, JSON.stringify(row));
      assert.equal(row.zeroSizedCells, 0, JSON.stringify(row));
      assert.deepEqual(row.overlaps, [], JSON.stringify(row));
      assert.ok(
        row.rowRight <= metrics.panelRight + 1 &&
          row.rowRight <= metrics.viewportWidth + 1,
        JSON.stringify({ row, panelRight: metrics.panelRight }),
      );
      if (row.buttonRect !== null) {
        assert.ok(
          row.buttonRect.width > 0 &&
            row.buttonRect.height > 0 &&
            row.buttonRect.right <= metrics.panelRight + 1 &&
            row.buttonRect.right <= metrics.viewportWidth + 1,
          JSON.stringify({ row, panelRight: metrics.panelRight }),
        );
      }
    }
  };

  const metrics = await inspectTable(0);
  assertTableMetrics(metrics, 8);

  for (const notice of [
    "종목 경고를 확인하지 못해 국내 후보를 이번에 뺐어요.",
    "종목 경고를 확인하지 못해 미국 후보를 이번에 뺐어요.",
  ]) {
    const target = candidates.getByText(notice, { exact: true });
    await target.scrollIntoViewIfNeeded();
    const box = await target.boundingBox();
    assert.ok(
      box !== null &&
        box.width > 0 &&
        box.height > 0 &&
        box.x + box.width <= metrics.panelRight + 1,
      `${notice}: ${JSON.stringify({ box, panelRight: metrics.panelRight })}`,
    );
  }

  for (const needle of [
    "삼성바이오로직스우선주",
    "Berkshire Hathaway Inc. Class B",
    "우선 추천",
    "긍정 검토",
    "교체 검토",
    "공시된 연간 재무가 없어요",
    "DART 키가 없어 재무를 읽지 못했어요",
    "설정 > 뉴스·데이터에 SEC 연락처를 넣으면 미국 재무를 채점해요",
    "일봉 이력이 부족해요",
    "다음 갱신 때 자동으로 채워요",
    "재무·시세 조회에 실패했어요",
  ]) {
    const target = table.getByText(needle, { exact: true }).first();
    await target.scrollIntoViewIfNeeded();
    const box = await target.boundingBox();
    assert.ok(
      box !== null &&
        box.width > 0 &&
        box.height > 0 &&
        box.x + box.width <= metrics.panelRight + 1 &&
        box.x + box.width <= sizes.minimum.width + 1,
      `${needle}: ${JSON.stringify({ box, panelRight: metrics.panelRight })}`,
    );
  }

  const heldToggle = candidates.getByRole("button", {
    name: /보유 종목과 비교 보기/u,
  });
  await heldToggle.scrollIntoViewIfNeeded();
  await heldToggle.click();
  const heldTable = candidates.locator("table").nth(1);
  await expect(heldTable).toBeVisible();
  const heldMetrics = await inspectTable(1);
  assertTableMetrics(heldMetrics, 2);
  await heldToggle.click();

  const samsungRow = table.locator("tbody tr", {
    hasText: "삼성바이오로직스우선주",
  });
  const detailButton = samsungRow.getByRole("button", {
    name: "삼성바이오로직스우선주",
  });
  await detailButton.scrollIntoViewIfNeeded();
  await detailButton.click({ trial: true });
  await detailButton.click();
  const close = page.getByRole("button", { name: "닫기", exact: true });
  await expect(close).toBeVisible();
  await close.click();
  await expect(detailButton).toBeVisible();
};

const checkStatusStressLayout = async (page) => {
  const parseDropsCard = page.locator("[data-ui-card]").filter({
    has: page.getByRole("heading", {
      name: "데이터 파싱 누락 기록",
      exact: true,
    }),
  });
  await parseDropsCard.scrollIntoViewIfNeeded();
  await expect(parseDropsCard).toBeVisible();

  const parseDropCheck = await parseDropsCard.evaluate((card) => {
    const viewportWidth = globalThis.innerWidth;
    const cardRect = card.getBoundingClientRect();
    const grid = card.querySelector("table");
    const captionText = (
      grid.querySelector("caption")?.textContent ?? ""
    ).trim();
    const badgeText = (
      card.querySelector("[data-badge]")?.textContent ?? ""
    ).trim();
    const rows = [...grid.querySelectorAll("tbody tr")];
    return {
      viewportWidth,
      cardRight: cardRect.right,
      tableRight: grid.getBoundingClientRect().right,
      captionText,
      badgeText,
      rowCount: rows.length,
      rows: rows.map((row) => {
        const cells = [...row.children];
        const rects = cells.map((cell) => {
          const rect = cell.getBoundingClientRect();
          return {
            text: (cell.textContent ?? "").trim(),
            left: rect.left,
            right: rect.right,
            width: rect.width,
            height: rect.height,
          };
        });
        const overlaps = [];
        for (let index = 0; index + 1 < rects.length; index += 1) {
          if (rects[index].right > rects[index + 1].left + 1) {
            overlaps.push(index);
          }
        }
        return { rects, overlaps };
      }),
    };
  });

  assert.equal(parseDropCheck.rowCount, 6, JSON.stringify(parseDropCheck));
  assert.equal(
    parseDropCheck.captionText,
    "데이터 파싱 누락 기록",
    JSON.stringify(parseDropCheck),
  );
  assert.equal(
    parseDropCheck.badgeText,
    "누락 감지",
    JSON.stringify(parseDropCheck),
  );
  assert.ok(
    parseDropCheck.tableRight <= sizes.minimum.width + 1 &&
      parseDropCheck.tableRight <= parseDropCheck.cardRight + 1,
    JSON.stringify(parseDropCheck),
  );
  for (const row of parseDropCheck.rows) {
    assert.deepEqual(row.overlaps, [], JSON.stringify(row));
    for (const cell of row.rects) {
      assert.ok(
        cell.width > 0 &&
          cell.height > 0 &&
          cell.left >= 0 &&
          cell.right <= sizes.minimum.width + 1,
        JSON.stringify(cell),
      );
    }
  }
  for (const expectedText of [
    "계정과목 미매핑",
    "통화·결산기간 불일치",
    "시각 형식 오류",
    "필수 항목 누락",
    "발행체 미연결",
    "근거·수치 검증 거절",
    "14",
    "7",
    "6",
    "3",
    "9",
    "2",
  ]) {
    const cell = parseDropsCard
      .getByText(expectedText, { exact: true })
      .first();
    await cell.scrollIntoViewIfNeeded();
    const box = await cell.boundingBox();
    assert.ok(
      box !== null &&
        box.width > 0 &&
        box.height > 0 &&
        box.x >= 0 &&
        box.x + box.width <= sizes.minimum.width + 1,
      `${expectedText}: ${JSON.stringify(box)}`,
    );
  }

  const dataCard = page.locator("[data-ui-card]").filter({
    has: page.getByRole("heading", { name: "데이터 수집", exact: true }),
  });
  await dataCard.scrollIntoViewIfNeeded();
  await expect(dataCard).toBeVisible();
  const dataCardWidth = await dataCard.evaluate((card) => ({
    cardRight: card.getBoundingClientRect().right,
    tableRight: card.querySelector("table").getBoundingClientRect().right,
  }));
  assert.ok(
    dataCardWidth.tableRight <= dataCardWidth.cardRight + 1 &&
      dataCardWidth.tableRight <= sizes.minimum.width + 1,
    JSON.stringify(dataCardWidth),
  );
  const actionButtons = dataCard.locator("tbody button");
  const buttonCount = await actionButtons.count();
  assert.ok(buttonCount >= 6, `buttonCount=${buttonCount}`);
  for (let index = 0; index < buttonCount; index += 1) {
    const button = actionButtons.nth(index);
    await button.scrollIntoViewIfNeeded();
    const box = await button.boundingBox();
    assert.ok(
      box !== null &&
        box.width > 0 &&
        box.height > 0 &&
        box.x >= 0 &&
        box.x + box.width <= sizes.minimum.width + 1,
      `data action button ${index}: ${JSON.stringify(box)}`,
    );
    if (await button.isEnabled()) {
      await button.click({ trial: true });
    }
  }

  const reconciliationCard = page.locator("[data-ui-card]").filter({
    has: page.getByRole("heading", { name: "토스 주문 대조", exact: true }),
  });
  await reconciliationCard.scrollIntoViewIfNeeded();
  const reconWidth = await reconciliationCard.evaluate((card) => ({
    cardRight: card.getBoundingClientRect().right,
    tableRight: card.querySelector("table").getBoundingClientRect().right,
  }));
  assert.ok(
    reconWidth.tableRight <= reconWidth.cardRight + 1 &&
      reconWidth.tableRight <= sizes.minimum.width + 1,
    JSON.stringify(reconWidth),
  );

  const recordsCard = page.locator("[data-ui-card]").filter({
    has: page.getByRole("heading", {
      name: "최근 점검 기록과 자세한 사유",
      exact: true,
    }),
  });
  await recordsCard.scrollIntoViewIfNeeded();
  const recordsWidth = await recordsCard.evaluate((card) => ({
    cardRight: card.getBoundingClientRect().right,
    tableRight: card.querySelector("table").getBoundingClientRect().right,
  }));
  assert.ok(
    recordsWidth.tableRight <= recordsWidth.cardRight + 1 &&
      recordsWidth.tableRight <= sizes.minimum.width + 1,
    JSON.stringify(recordsWidth),
  );
};

const checkTransactionsStickyLayout = async (page) => {
  const scrollMetrics = await page.evaluate(async () => {
    const card = globalThis.document.querySelector("[data-ui-card]");
    const viewport = card.querySelector("[data-scroll-viewport]");
    const grid = viewport.querySelector("table");
    const thead = grid.querySelector("thead");
    const tbody = grid.querySelector("tbody");
    const initialScrollHeight = viewport.scrollHeight;
    const initialClientHeight = viewport.clientHeight;
    viewport.scrollTop = 180;
    await new Promise((done) =>
      globalThis.requestAnimationFrame(() =>
        globalThis.requestAnimationFrame(done),
      ),
    );
    const viewportRect = viewport.getBoundingClientRect();
    const theadRect = thead.getBoundingClientRect();
    const headerHits = [...thead.querySelectorAll("th")].map((th) => {
      const rect = th.getBoundingClientRect();
      const midX = rect.left + rect.width / 2;
      const midY = rect.top + rect.height / 2;
      const hit = globalThis.document.elementFromPoint(midX, midY);
      return {
        label: (th.textContent ?? "").trim(),
        rect: {
          left: rect.left,
          right: rect.right,
          top: rect.top,
          bottom: rect.bottom,
        },
        inThead: hit !== null && thead.contains(hit),
        hitTag: hit?.tagName ?? null,
      };
    });
    const probeY = theadRect.bottom + 8;
    const probeXs = headerHits.map(
      (entry) => (entry.rect.left + entry.rect.right) / 2,
    );
    const bodyHits = probeXs.map((x) => {
      const hit = globalThis.document.elementFromPoint(x, probeY);
      return {
        x,
        y: probeY,
        inTbody: hit !== null && tbody.contains(hit),
        hitTag: hit?.tagName ?? null,
      };
    });
    const visibleRowCheck = [...tbody.querySelectorAll("tr")]
      .map((row, rowIndex) => ({
        row,
        rowIndex,
        rect: row.getBoundingClientRect(),
      }))
      .filter(
        ({ rect }) =>
          rect.bottom > theadRect.bottom + 1 &&
          rect.top < viewportRect.bottom - 1,
      )
      .map(({ row, rowIndex, rect }) => {
        const rects = [...row.children].map((cell) => {
          const cellRect = cell.getBoundingClientRect();
          return { left: cellRect.left, right: cellRect.right };
        });
        const overlaps = [];
        for (let index = 0; index + 1 < rects.length; index += 1) {
          if (rects[index].right > rects[index + 1].left + 1) {
            overlaps.push(index);
          }
        }
        return {
          rowIndex,
          rowTop: rect.top,
          rowBottom: rect.bottom,
          rowRight: rect.right,
          overlaps,
        };
      });
    return {
      initialScrollHeight,
      initialClientHeight,
      scrollTop: viewport.scrollTop,
      viewportTop: viewportRect.top,
      viewportRight: viewportRect.right,
      windowWidth: globalThis.innerWidth,
      tableRight: grid.getBoundingClientRect().right,
      theadTop: theadRect.top,
      theadBottom: theadRect.bottom,
      rowCount: tbody.querySelectorAll("tr").length,
      headerHits,
      bodyHits,
      visibleRowCheck,
    };
  });

  assert.ok(scrollMetrics.rowCount >= 28, JSON.stringify(scrollMetrics));
  assert.ok(
    scrollMetrics.initialScrollHeight > scrollMetrics.initialClientHeight,
    JSON.stringify(scrollMetrics),
  );
  assert.ok(scrollMetrics.scrollTop > 0, JSON.stringify(scrollMetrics));
  assert.ok(
    scrollMetrics.theadTop >= scrollMetrics.viewportTop - 1 &&
      scrollMetrics.theadTop <= scrollMetrics.viewportTop + 4,
    JSON.stringify(scrollMetrics),
  );
  assert.ok(
    scrollMetrics.tableRight <= scrollMetrics.viewportRight + 1 &&
      scrollMetrics.tableRight <= scrollMetrics.windowWidth + 1,
    JSON.stringify(scrollMetrics),
  );
  for (const hit of scrollMetrics.headerHits) {
    assert.equal(hit.inThead, true, JSON.stringify(hit));
  }
  for (const hit of scrollMetrics.bodyHits) {
    assert.equal(hit.inTbody, true, JSON.stringify(hit));
  }
  assert.ok(
    scrollMetrics.visibleRowCheck.length >= 4 &&
      scrollMetrics.visibleRowCheck[0].rowIndex > 0,
    JSON.stringify(scrollMetrics.visibleRowCheck),
  );
  for (const row of scrollMetrics.visibleRowCheck) {
    assert.deepEqual(row.overlaps, [], JSON.stringify(row));
    assert.ok(
      row.rowRight <= scrollMetrics.viewportRight + 1,
      JSON.stringify(row),
    );
  }
  const vanishedBadge = page
    .getByText("토스에서 사라짐", { exact: true })
    .first();
  await vanishedBadge.scrollIntoViewIfNeeded();
  const badgeBox = await vanishedBadge.boundingBox();
  assert.ok(
    badgeBox !== null &&
      badgeBox.width > 0 &&
      badgeBox.height > 0 &&
      badgeBox.x >= 0 &&
      badgeBox.x + badgeBox.width <= sizes.minimum.width + 1,
    JSON.stringify(badgeBox),
  );
};

test("960x640 최소 창에서 최장 문구·혼합 상태 스트레스 3대 화면이 잘림과 sticky 헤더 겹침 없이 렌더링된다", async () => {
  await withAuditServer(async (target) => {
    for (const theme of themes) {
      for (const [scenario, verify] of [
        ["home-research-stress", checkComparisonLayout],
        ["status-stress", checkStatusStressLayout],
        ["transactions-stress", checkTransactionsStickyLayout],
      ]) {
        const { context, page, errors } = await openMinimum(
          target,
          scenario,
          theme,
        );
        try {
          await assertNoWindowFillIssues(page, errors, `${scenario} ${theme}`);
          await verify(page);
        } finally {
          await context.close();
        }
      }
    }
  });
});
