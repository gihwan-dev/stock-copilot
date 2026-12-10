import ts from "typescript";
import { semanticName, semanticVariants } from "./ds-semantic-variants.mjs";
import { propertyName } from "./ds-boundaries.mjs";
import { CHART_NUMBER_ALLOWLIST } from "./allowlists.mjs";

const optional = (type) =>
  (type.flags & (ts.TypeFlags.Undefined | ts.TypeFlags.Null)) !== 0;
const from = (symbol, pattern) =>
  (symbol?.declarations ?? []).some((d) =>
    pattern.test(d.getSourceFile().fileName),
  );
const tokenProperty =
  /^(textColor|bg|tone|gap|rowGap|columnGap|spacing|padding(?:Top|Bottom|Left|Right|Inline|Block|X|Y)?|margin(?:Top|Bottom|Left|Right|Inline|Block|X|Y)?|[pm][xytrblse]?|color|background|backgroundColor|borderColor|outlineColor|fill|stroke|size|radius|borderRadius|borderWidth|font|fontFamily|typography|textStyle|textSize|lineHeight|letterSpacing|fontWeight|fontSize|width|height|minWidth|maxWidth|minHeight|maxHeight|shadow|opacity|zIndex|duration|easing)$/u;
const reactType = (type, names) =>
  names.includes(type.getSymbol()?.name) &&
  from(type.getSymbol(), /\/@types\/react\/index\.d\.ts$/u);
const generatedReference = (checker, node, seen = new Set()) => {
  if (node === undefined || seen.has(node)) return false;
  seen.add(node);
  if (/\/src\/shared\/ds\/tokens\.ts$/u.test(node.getSourceFile().fileName))
    return true;
  if (ts.isTypeReferenceNode(node)) {
    const symbol = checker.getSymbolAtLocation(node.typeName);
    const resolved =
      symbol && (symbol.flags & ts.SymbolFlags.Alias) !== 0
        ? checker.getAliasedSymbol(symbol)
        : symbol;
    if (
      (resolved?.declarations ?? []).some((d) =>
        generatedReference(checker, d, seen),
      )
    )
      return true;
  }
  return (
    ts.forEachChild(
      node,
      (child) => generatedReference(checker, child, seen) || undefined,
    ) === true
  );
};
export const publicProps = {
  meta: {
    type: "problem",
    schema: [],
    messages: {
      lowercase: "요소를 돌려주는 공개 함수의 이름은 대문자로 시작한다.",
      forbidden:
        "공개 props는 닫힌 값 계약이다. HTML 전달·DOM 이벤트·콜백 ref·자유 스타일 대신 토큰 이름과 값만 받는다.",
    },
  },
  create(ctx) {
    const services = ctx.sourceCode.parserServices;
    const checker = services.program?.getTypeChecker();
    if (checker === undefined) return {};
    const semantics = semanticVariants(ctx);
    const report = (node) => ctx.report({ node, messageId: "forbidden" });
    const tokenNames = new Set();
    if (checker !== undefined)
      for (const file of services.program.getSourceFiles()) {
        if (!/\/src\/shared\/ds\/tokens\.ts$/u.test(file.fileName)) continue;
        const symbol = checker.getSymbolAtLocation(file);
        if (symbol !== undefined)
          for (const entry of checker.getExportsOfModule(symbol)) {
            const type = checker.getDeclaredTypeOfSymbol(entry);
            for (const item of type.isUnion() ? type.types : [type])
              if ((item.flags & ts.TypeFlags.StringLiteral) !== 0)
                tokenNames.add(item.value);
          }
      }
    const tokenValue = (type) =>
      type.isUnion()
        ? type.types.every(tokenValue)
        : optional(type) ||
          ((type.flags & ts.TypeFlags.StringLiteral) !== 0 &&
            tokenNames.has(type.value));
    const library = (type) =>
      from(
        type.getSymbol(),
        /\/(?:lib\.[^/]+\.d\.ts|@types\/react\/index\.d\.ts)$/u,
      );
    const argumentsOf = (type) => [
      ...(type.aliasTypeArguments ?? []),
      ...((type.objectFlags & ts.ObjectFlags.Reference) !== 0
        ? checker.getTypeArguments(type)
        : []),
    ];
    const layoutValue = (type) => {
      if (type.isUnion()) return type.types.every(layoutValue);
      if (optional(type)) return true;
      if ((type.flags & ts.TypeFlags.NumberLiteral) !== 0)
        return [3, 4, 6, 8, 9, 12].includes(type.value);
      if (
        (type.flags & ts.TypeFlags.Object) === 0 ||
        checker.getIndexInfosOfType(type).length !== 0
      )
        return false;
      const properties = checker.getPropertiesOfType(type);
      return (
        properties.length > 0 &&
        properties.every(
          (p) =>
            ["narrow", "medium", "wide"].includes(p.name) &&
            layoutValue(checker.getTypeOfSymbol(p)),
        )
      );
    };
    const tokenCategory = (name) => {
      if (/color|^bg$|^tone$|background|fill|stroke/iu.test(name))
        return "ColorToken";
      if (/gap|spacing|padding|margin|^[pm][xytrblse]?$/u.test(name))
        return "SpacingToken";
      if (/radius/iu.test(name)) return "RadiusToken";
      if (name === "fontFamily") return "FontToken";
      return undefined;
    };
    const categoryNames = new Map();
    for (const file of services.program.getSourceFiles()) {
      if (!/\/src\/shared\/ds\/tokens\.ts$/u.test(file.fileName)) continue;
      const symbol = checker.getSymbolAtLocation(file);
      if (symbol === undefined) continue;
      for (const entry of checker.getExportsOfModule(symbol)) {
        const type = checker.getDeclaredTypeOfSymbol(entry);
        categoryNames.set(
          entry.name,
          new Set((type.isUnion() ? type.types : [type]).map((t) => t.value)),
        );
      }
    }
    const openSemanticString = (type) =>
      type.isUnionOrIntersection()
        ? type.types.some(openSemanticString)
        : (type.flags & ts.TypeFlags.StringLike) !== 0 &&
          (type.flags & ts.TypeFlags.StringLiteral) === 0;
    const propertyBad = (p, seen, depth) => {
      const value = checker.getTypeOfSymbol(p);
      if (["className", "style"].includes(p.name)) return true;
      if (p.name === "ref")
        return (value.isUnion() ? value.types : [value]).some(
          (t) =>
            (t.flags & ts.TypeFlags.Undefined) === 0 &&
            !reactType(t, ["RefObject"]),
        );
      if (
        (p.declarations ?? []).some((d) => semantics.colorType(d.type)) &&
        !["textColor", "bg", "color"].includes(p.name)
      )
        return true;
      if (semanticName(p.name))
        return openSemanticString(value) || badValue(value, seen, depth + 1);
      if (tokenProperty.test(p.name)) {
        const category = categoryNames.get(tokenCategory(p.name));
        const values = value.isUnion() ? value.types : [value];
        return (
          !tokenValue(value) ||
          (category !== undefined &&
            values.some((t) => !optional(t) && !category.has(t.value))) ||
          !(p.declarations ?? []).some(
            (d) =>
              generatedReference(checker, d.type) ||
              (["textColor", "bg", "color"].includes(p.name) &&
                semantics.colorType(d.type)),
          )
        );
      }
      if (["columns", "span"].includes(p.name)) return !layoutValue(value);
      if (
        /^(amount|money|price)$/u.test(p.name) &&
        (value.isUnion() ? value.types : [value]).some(
          (t) => !optional(t) && (t.flags & ts.TypeFlags.Object) === 0,
        )
      )
        return true;
      return badValue(value, seen, depth + 1);
    };
    const badValue = (type, seen = new Set(), depth = 0) => {
      if (seen.has(type)) return false;
      if (depth > 32) return true;
      seen.add(type);
      if (optional(type)) return false;
      if (
        type.aliasSymbol?.name === "ReactNode" &&
        from(type.aliasSymbol, /\/@types\/react\/index\.d\.ts$/u)
      )
        return false;
      if (type.isUnionOrIntersection())
        return type.types.some((t) => badValue(t, seen, depth + 1));
      if ((type.flags & ts.TypeFlags.TypeParameter) !== 0) {
        const constraint = checker.getBaseConstraintOfType(type);
        return (
          constraint !== undefined && badValue(constraint, seen, depth + 1)
        );
      }
      if (
        (type.flags &
          (ts.TypeFlags.Any |
            ts.TypeFlags.Unknown |
            ts.TypeFlags.Number |
            ts.TypeFlags.BigIntLike)) !==
        0
      )
        return true;
      if (
        from(
          type.getSymbol(),
          /\/lib\.dom(?:\.iterable|\.asynciterable)?\.d\.ts$/u,
        )
      )
        return true;
      if (
        from(type.getSymbol(), /\/@types\/react\/index\.d\.ts$/u) &&
        /Event$/u.test(type.getSymbol()?.name ?? "")
      )
        return true;
      if (reactType(type, ["ReactElement", "ReactPortal"])) return false;
      if (reactType(type, ["FunctionComponent", "ComponentClass"])) {
        const props = argumentsOf(type)[0];
        return props !== undefined && badProps(props, seen, depth + 1);
      }
      if (checker.isArrayType(type) || checker.isTupleType(type))
        return checker
          .getTypeArguments(type)
          .some((t) => badValue(t, seen, depth + 1));
      if (library(type))
        return (
          !["Array", "ReadonlyArray"].includes(type.getSymbol()?.name) &&
          argumentsOf(type).some((t) => badValue(t, seen, depth + 1))
        );
      if (
        (type.aliasTypeArguments ?? []).some((t) =>
          badValue(t, seen, depth + 1),
        )
      )
        return true;
      if (
        (type.flags &
          (ts.TypeFlags.StringLike |
            ts.TypeFlags.BooleanLike |
            ts.TypeFlags.ESSymbolLike |
            ts.TypeFlags.NumberLiteral)) !==
        0
      )
        return false;
      const signatures = type.getCallSignatures();
      if (signatures.length !== 0)
        return signatures.some(
          (s) =>
            s
              .getParameters()
              .some((p) =>
                badValue(checker.getTypeOfSymbol(p), seen, depth + 1),
              ) || badValue(s.getReturnType(), seen, depth + 1),
        );
      if ((type.flags & ts.TypeFlags.Object) === 0) return false;
      if (checker.getIndexInfosOfType(type).length !== 0) return true;
      return checker
        .getPropertiesOfType(type)
        .some((p) => propertyBad(p, seen, depth + 1));
    };
    const genericProps = (type, seen = new Set()) => {
      if (seen.has(type)) return false;
      seen.add(type);
      return (
        (type.flags & ts.TypeFlags.TypeParameter) !== 0 ||
        (type.types ?? []).some((t) => genericProps(t, seen)) ||
        (type.aliasTypeArguments ?? []).some((t) => genericProps(t, seen))
      );
    };
    const badProps = (type, seen = new Set(), depth = 0) => {
      if (depth > 32) return true;
      if (type.isUnionOrIntersection())
        return type.types.some((t) => badProps(t, seen, depth + 1));
      if (
        (type.flags &
          (ts.TypeFlags.TypeParameter |
            ts.TypeFlags.Any |
            ts.TypeFlags.Unknown)) !==
          0 ||
        genericProps(type)
      )
        return true;
      if (checker.getIndexInfosOfType(type).length !== 0) return true;
      return checker
        .getPropertiesOfType(type)
        .some((p) => propertyBad(p, seen, depth + 1));
    };
    const badExport = (type, seen = new Set(), depth = 0) => {
      if (seen.has(type)) return false;
      if (depth > 8) return true;
      seen.add(type);
      if (type.isUnionOrIntersection())
        return type.types.some((t) => badExport(t, seen, depth + 1));
      if (
        type.getCallSignatures().some((signature) => {
          const props = signature.getParameters()[0];
          return (
            props !== undefined && badProps(checker.getTypeOfSymbol(props))
          );
        })
      )
        return true;
      if (library(type) || (type.flags & ts.TypeFlags.Object) === 0)
        return false;
      return checker
        .getPropertiesOfType(type)
        .some((p) => badExport(checker.getTypeOfSymbol(p), seen, depth + 1));
    };
    let elementTarget;
    for (const file of services.program.getSourceFiles()) {
      if (!/\/@types\/react\/index\.d\.ts$/u.test(file.fileName)) continue;
      const visit = (node) => {
        if (ts.isInterfaceDeclaration(node) && node.name.text === "Element")
          elementTarget = checker.getTypeAtLocation(node);
        ts.forEachChild(node, visit);
      };
      visit(file);
    }
    const elementResult = (type) => {
      const resolved = checker.getAwaitedType(type) ?? type;
      if (resolved.isUnionOrIntersection())
        return resolved.types.some(elementResult);
      if (
        (resolved.flags &
          (ts.TypeFlags.Any | ts.TypeFlags.Unknown | ts.TypeFlags.Never)) !==
        0
      )
        return false;
      return (
        reactType(resolved, ["ReactElement", "ReactPortal", "Element"]) ||
        (elementTarget !== undefined &&
          checker.isTypeAssignableTo(resolved, elementTarget))
      );
    };
    const elementFunction = (type) =>
      type
        .getCallSignatures()
        .some((signature) => elementResult(signature.getReturnType()));
    const elementReturning = (type, seen = new Set()) => {
      if (seen.has(type)) return false;
      seen.add(type);
      if (type.isUnionOrIntersection())
        return type.types.some((t) => elementReturning(t, seen));
      if (elementFunction(type)) return true;
      if (library(type) || (type.flags & ts.TypeFlags.Object) === 0)
        return false;
      return checker
        .getPropertiesOfType(type)
        .some((p) => elementReturning(checker.getTypeOfSymbol(p), seen));
    };
    const lowercaseElement = (type, name, seen = new Set()) => {
      if (seen.has(type)) return false;
      seen.add(type);
      if (type.isUnionOrIntersection())
        return type.types.some((t) => lowercaseElement(t, name, seen));
      if (elementFunction(type) && !/^[A-Z]/u.test(name)) return true;
      if (library(type) || (type.flags & ts.TypeFlags.Object) === 0)
        return false;
      return checker
        .getPropertiesOfType(type)
        .some((p) =>
          lowercaseElement(checker.getTypeOfSymbol(p), p.name, seen),
        );
    };
    const openGeneric = (type, seen = new Set()) => {
      if (seen.has(type)) return false;
      seen.add(type);
      if ((type.flags & ts.TypeFlags.TypeParameter) !== 0)
        return checker.getBaseConstraintOfType(type) === undefined;
      if (type.isUnionOrIntersection())
        return type.types.some((t) => openGeneric(t, seen));
      if (argumentsOf(type).some((t) => openGeneric(t, seen))) return true;
      if (library(type) || (type.flags & ts.TypeFlags.Object) === 0)
        return false;
      return checker
        .getPropertiesOfType(type)
        .some((p) => openGeneric(checker.getTypeOfSymbol(p), seen));
    };
    const callbackProperties = (objects, key, seen) =>
      objects.flatMap((object) =>
        object.type === "ObjectExpression"
          ? object.properties.flatMap((entry) =>
              entry.type === "Property" && propertyName(entry.key) === key
                ? callbackValues(entry.value, new Set(seen))
                : [],
            )
          : [],
      );
    const callbackValues = (expression, seen = new Set()) => {
      if (expression === undefined) return [];
      if (expression.type === "ConditionalExpression")
        return [expression.consequent, expression.alternate].flatMap((branch) =>
          callbackValues(branch, new Set(seen)),
        );
      if (expression.type === "MemberExpression") {
        const keyType = services.getTypeAtLocation(expression.property);
        const key =
          expression.computed &&
          (keyType.flags & ts.TypeFlags.StringLiteral) !== 0
            ? keyType.value
            : propertyName(expression.property);
        const values = callbackProperties(
          callbackValues(expression.object, new Set(seen)),
          key,
          seen,
        );
        return values.length === 0 ? [expression] : values;
      }
      if (expression.type !== "Identifier") return [expression];
      const symbol = checker.getSymbolAtLocation(
        services.esTreeNodeToTSNodeMap.get(expression),
      );
      if (symbol === undefined || seen.has(symbol)) return [];
      seen.add(symbol);
      const values = (symbol.declarations ?? []).flatMap((declaration) => {
        if (ts.isFunctionDeclaration(declaration))
          return callbackValues(
            services.tsNodeToESTreeNodeMap.get(declaration),
            seen,
          );
        if (ts.isVariableDeclaration(declaration))
          return callbackValues(
            services.tsNodeToESTreeNodeMap.get(declaration.initializer),
            seen,
          );
        if (
          ts.isBindingElement(declaration) &&
          ts.isVariableDeclaration(declaration.parent.parent)
        ) {
          const key = propertyName(
            services.tsNodeToESTreeNodeMap.get(
              declaration.propertyName ?? declaration.name,
            ),
          );
          return callbackProperties(
            callbackValues(
              services.tsNodeToESTreeNodeMap.get(
                declaration.parent.parent.initializer,
              ),
              seen,
            ),
            key,
            seen,
          );
        }
        return [];
      });
      return values.length === 0 ? [expression] : values;
    };
    const callbackScalar = (type) =>
      type.isUnion()
        ? type.types.every(callbackScalar)
        : type.isIntersection()
          ? type.types.some(callbackScalar)
          : (type.flags &
              (ts.TypeFlags.StringLike |
                ts.TypeFlags.NumberLike |
                ts.TypeFlags.BigIntLike |
                ts.TypeFlags.BooleanLike |
                ts.TypeFlags.ESSymbolLike |
                ts.TypeFlags.Null |
                ts.TypeFlags.Undefined |
                ts.TypeFlags.Void)) !==
            0;
    const directForwarding = (expression) => {
      if (
        ![
          "ArrowFunctionExpression",
          "FunctionExpression",
          "FunctionDeclaration",
        ].includes(expression.type)
      )
        return false;
      const symbolOf = (node) =>
        checker.getSymbolAtLocation(services.esTreeNodeToTSNodeMap.get(node));
      const incoming = new Set(
        expression.params.filter((p) => p.type === "Identifier").map(symbolOf),
      );
      const owners = [];
      let parent = expression.parent;
      while (parent !== undefined && parent !== null) {
        if (
          [
            "ArrowFunctionExpression",
            "FunctionExpression",
            "FunctionDeclaration",
          ].includes(parent.type)
        )
          owners.push(parent);
        parent = parent.parent;
      }
      const roots = new Set(
        owners.flatMap((owner) =>
          owner.params.flatMap((p) =>
            p.type === "Identifier"
              ? [symbolOf(p)]
              : p.type === "ObjectPattern"
                ? p.properties
                    .filter(
                      (entry) =>
                        entry.type === "Property" &&
                        entry.value.type === "Identifier",
                    )
                    .map((entry) => symbolOf(entry.value))
                : [],
          ),
        ),
      );
      const rooted = (node, seen = new Set()) => {
        if (node?.type === "ConditionalExpression")
          return [node.consequent, node.alternate].some((branch) =>
            rooted(branch, new Set(seen)),
          );
        if (node?.type === "LogicalExpression")
          return [node.left, node.right].some((branch) =>
            rooted(branch, new Set(seen)),
          );
        if (node?.type === "MemberExpression")
          return (
            rooted(node.object, new Set(seen)) ||
            callbackValues(node, new Set(seen)).some(
              (value) => value !== node && rooted(value, new Set(seen)),
            )
          );
        if (node?.type !== "Identifier") return false;
        const symbol = symbolOf(node);
        if (roots.has(symbol)) return true;
        if (seen.has(symbol)) return false;
        seen.add(symbol);
        return (symbol?.declarations ?? []).some((declaration) => {
          const initializer = ts.isVariableDeclaration(declaration)
            ? declaration.initializer
            : ts.isBindingElement(declaration) &&
                ts.isVariableDeclaration(declaration.parent.parent)
              ? declaration.parent.parent.initializer
              : undefined;
          return (
            initializer !== undefined &&
            rooted(services.tsNodeToESTreeNodeMap.get(initializer), seen)
          );
        });
      };
      const unprocessed = (node, seen = new Set()) => {
        if (node.type === "ConditionalExpression")
          return [node.consequent, node.alternate].some((branch) =>
            unprocessed(branch, new Set(seen)),
          );
        if (node.type === "LogicalExpression")
          return [node.left, node.right].some((branch) =>
            unprocessed(branch, new Set(seen)),
          );
        if (node.type === "SpreadElement")
          return unprocessed(node.argument, seen);
        if (node.type === "ArrayExpression")
          return node.elements.some(
            (element) =>
              element !== null && unprocessed(element, new Set(seen)),
          );
        if (node.type === "ObjectExpression")
          return node.properties.some((entry) =>
            unprocessed(
              entry.type === "Property" ? entry.value : entry,
              new Set(seen),
            ),
          );
        if (node.type === "MemberExpression")
          return (
            !callbackScalar(services.getTypeAtLocation(node)) &&
            unprocessed(node.object, seen)
          );
        if (node.type !== "Identifier") return false;
        const symbol = symbolOf(node);
        if (incoming.has(symbol)) return true;
        if (seen.has(symbol)) return false;
        seen.add(symbol);
        return (symbol?.declarations ?? []).some(
          (declaration) =>
            ts.isVariableDeclaration(declaration) &&
            declaration.initializer !== undefined &&
            unprocessed(
              services.tsNodeToESTreeNodeMap.get(declaration.initializer),
              seen,
            ),
        );
      };
      const visit = (node) => {
        if (
          node.type === "CallExpression" &&
          rooted(node.callee) &&
          node.arguments.some((argument) => unprocessed(argument))
        )
          return true;
        return (ctx.sourceCode.visitorKeys[node.type] ?? []).some((key) => {
          const value = node[key];
          return Array.isArray(value)
            ? value.some((child) => child !== null && visit(child))
            : value !== null && value !== undefined && visit(value);
        });
      };
      return visit(expression.body);
    };
    const inspectedCallbacks = new Set();
    const inspectCallback = (node) => {
      if (inspectedCallbacks.has(node)) return;
      inspectedCallbacks.add(node);
      if (directForwarding(node)) report(node);
    };
    const inspectContextualCallback = (node) => {
      const type = checker.getContextualType(
        services.esTreeNodeToTSNodeMap.get(node),
      );
      if (type === undefined) return;
      const signatures = checker.getNonNullableType(type).getCallSignatures();
      if (
        signatures.some(
          (signature) =>
            signature.declaration !== undefined &&
            /\/node_modules\/(?:@base-ui\/react|react-resizable-panels)\//u.test(
              signature.declaration.getSourceFile().fileName,
            ),
        )
      )
        inspectCallback(node);
    };
    return {
      ArrowFunctionExpression: inspectContextualCallback,
      FunctionExpression: inspectContextualCallback,
      "Program:exit"(node) {
        if (checker === undefined) return;
        const source = services.esTreeNodeToTSNodeMap.get(node);
        const module = checker.getSymbolAtLocation(source);
        if (module === undefined) return;
        for (const fn of semantics.violations(source))
          report(services.tsNodeToESTreeNodeMap.get(fn));
        for (const exported of checker.getExportsOfModule(module)) {
          const type = checker.getTypeOfSymbolAtLocation(exported, source);
          const upper = /^[A-Z]/u.test(exported.name);
          const element = elementReturning(type);
          if (!upper && !element) continue;
          if (badExport(type)) report(node);
          if (lowercaseElement(type, exported.name))
            ctx.report({ node, messageId: "lowercase" });
        }
      },
      RestElement(node) {
        if (node.parent.type === "ObjectPattern") report(node);
      },
      JSXSpreadAttribute: report,
      JSXAttribute(node) {
        if (
          node.value?.type === "JSXExpressionContainer" &&
          openGeneric(services.getTypeAtLocation(node.value.expression))
        )
          return report(node);
        if (
          node.parent.name.type !== "JSXMemberExpression" &&
          !/^[A-Z]/u.test(propertyName(node.parent.name) ?? "")
        )
          return;
        const filename = ctx.filename.replaceAll(String.fromCharCode(92), "/");
        if (
          CHART_NUMBER_ALLOWLIST.some((file) => filename.endsWith("/" + file))
        )
          return;
        if (semanticName(node.name.name)) {
          const tag = services.esTreeNodeToTSNodeMap.get(node.parent.name);
          const type = checker.getTypeAtLocation(tag);
          for (const signature of type.getCallSignatures()) {
            const props = signature.getParameters()[0];
            if (props === undefined) continue;
            const property = checker.getPropertyOfType(
              checker.getTypeOfSymbolAtLocation(props, tag),
              node.name.name,
            );
            if (property !== undefined && propertyBad(property, new Set(), 0))
              return report(node);
          }
        }
        if (
          node.value?.type === "Literal" &&
          typeof node.value.value === "string"
        ) {
          if (
            tokenProperty.test(node.name.name) &&
            !semanticName(node.name.name) &&
            !tokenNames.has(node.value.value)
          )
            report(node);
          return;
        }
        const expression =
          node.value?.type === "JSXExpressionContainer"
            ? node.value.expression
            : node.value;
        if (expression === undefined || expression === null) return;
        const type = services.getTypeAtLocation(expression);
        if (["columns", "span"].includes(node.name.name) && layoutValue(type))
          return;
        if (
          tokenProperty.test(node.name.name) &&
          !semanticName(node.name.name) &&
          !tokenValue(type)
        )
          return report(node);
        const tag = services.esTreeNodeToTSNodeMap.get(node.parent.name);
        const symbol = checker.getSymbolAtLocation(tag);
        const resolved =
          symbol && (symbol.flags & ts.SymbolFlags.Alias) !== 0
            ? checker.getAliasedSymbol(symbol)
            : symbol;
        if (
          resolved?.declarations?.some((d) =>
            /\/node_modules\/react-markdown\//u.test(
              d
                .getSourceFile()
                .fileName.replaceAll(String.fromCharCode(92), "/"),
            ),
          ) &&
          ["components", "remarkPlugins"].includes(node.name.name) &&
          ctx.filename
            .replaceAll(String.fromCharCode(92), "/")
            .endsWith("/src/shared/ds/Markdown.tsx")
        )
          return;
        const dockLayout =
          filename.endsWith("/src/shared/ds/docking/DockWorkspace.tsx") &&
          resolved?.name === "Layout" &&
          from(resolved, /\/flexlayout-react\/types\/view\/Layout\.d\.ts$/u);
        if (
          dockLayout &&
          node.name.name === "model" &&
          from(
            type.getSymbol(),
            /\/flexlayout-react\/types\/model\/Model\.d\.ts$/u,
          )
        )
          return;
        const internalLibrary =
          from(
            resolved,
            /\/node_modules\/(?:@base-ui\/react|react-resizable-panels)\//u,
          ) ||
          (dockLayout &&
            [
              "factory",
              "onContextMenu",
              "onRenderTabSet",
              "onTabSetPlaceHolder",
            ].includes(node.name.name));
        if (internalLibrary && type.getCallSignatures().length !== 0) {
          for (const callback of callbackValues(expression))
            inspectCallback(callback);
          return;
        }
        const contextual = checker.getContextualType(
          services.esTreeNodeToTSNodeMap.get(expression),
        );
        if (
          (badValue(type) ||
            (!internalLibrary &&
              contextual !== undefined &&
              badValue(contextual))) &&
          !["ref", "children"].includes(node.name.name)
        )
          report(node);
      },
      CallExpression(node) {
        if (
          propertyName(node.callee) === "forwardRef" ||
          propertyName(node.callee.property) === "forwardRef"
        )
          report(node);
      },
    };
  },
};
