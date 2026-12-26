(() => {
  "use strict";

  const DEFAULT_FILENAMES = {
    python: "app.py",
    rust: "src/lib.rs",
    typescript: "app.ts",
    go: "main.go",
    bash: "app.sh",
  };

  const LEXICAL_PREDICATES = new Set(["mentioned", "word", "last_word", "split"]);
  const PRIORITY_PREDICATES = [
    "module", "def", "call", "target", "arg", "imports", "imports_package",
    "dynamic", "catches", "async", "awaited", "discarded", "field_type",
    "param", "param_type", "returns", "raises", "flow", "route", "request", "file",
  ];

  const state = {
    examples: [],
    currentExampleId: null,
    language: "python",
    filename: "app.py",
    activeVariant: "bad",
    badCode: "",
    goodCode: "",
    rule: "",
    expectedByVariant: { bad: "fail", good: "pass" },
    goodSlug: "compliant",
    badSlug: "violation",
    autorun: true,
    activePanel: "findings",
    lastResult: null,
    lastTestResult: null,
    selectedPredicate: "all",
    showLexicalFacts: false,
    factsFilter: "",
    focusedCodeLine: null,
    debounceTimer: null,
    evalSeq: 0,
    toastTimer: null,
    previousFocus: null,
  };

  const dom = {};

  function $(id) {
    return document.getElementById(id);
  }

  function escapeHtml(text) {
    return text
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;");
  }

  function slugify(raw, fallback) {
    const cleaned = String(raw || "")
      .toLowerCase()
      .replace(/[^a-z0-9_-]+/g, "-")
      .replace(/^[-_]+|[-_]+$/g, "")
      .slice(0, 48);
    return /^[a-z0-9]/.test(cleaned) ? cleaned : fallback;
  }

  // A rule's fixtures are in a directory with exactly its name.
  function ruleSlug(raw) {
    const id = String(raw || "").trim();
    return /^[A-Za-z0-9][A-Za-z0-9_.-]{0,63}$/.test(id) ? id : slugify(id, "custom-rule");
  }

  function extractRuleId(ruleText) {
    const m = ruleText.match(/^\s*rule\(\s*"([A-Za-z0-9_.-]+)"\s*,/m);
    return m ? ruleSlug(m[1]) : "custom-rule";
  }

  function extractRuleErrorLine(errText) {
    if (!errText) return null;
    const m = errText.match(/(?:\.lp:|line\s+)(\d+)/i);
    return m ? parseInt(m[1], 10) : null;
  }

  function showToast(message) {
    dom.toast.textContent = message;
    dom.toast.classList.add("is-visible");
    clearTimeout(state.toastTimer);
    state.toastTimer = setTimeout(() => {
      dom.toast.classList.remove("is-visible");
    }, 2600);
  }

  /* =========================================================================
   * Lightweight Syntax Highlighters (.lp, Python, Rust, TypeScript, Go, Bash)
   * ========================================================================= */

  function highlightLp(src) {
    const tokenRe = /(%[^\n]*)|("(?:\\.|[^"\\])*")|(\b(?:rule|title|why|fix|applies|scope|violation|advice|external|unknown|on_unknown|exemplar|exclude|off)\b)|(\b(?:not|error|warn|python|rust|typescript|go|bash|code|test|public|private|package|swallows|handles|reraises|explained)\b)|(#[a-z]+)|(:-|\|\||&&|!=|<=|>=)|(\b[A-Z_][A-Za-z0-9_]*\b)|(\b\d+\b)|(\b[a-z][a-z0-9_]*(?=\())/g;
    let out = "";
    let last = 0;
    let m;
    while ((m = tokenRe.exec(src)) !== null) {
      if (m.index > last) out += escapeHtml(src.slice(last, m.index));
      const tok = escapeHtml(m[0]);
      if (m[1]) out += `<span class="tok-comment">${tok}</span>`;
      else if (m[2]) out += `<span class="tok-string">${tok}</span>`;
      else if (m[3]) out += `<span class="tok-meta">${tok}</span>`;
      else if (m[4]) out += `<span class="tok-keyword">${tok}</span>`;
      else if (m[5] || m[6]) out += `<span class="tok-op">${tok}</span>`;
      else if (m[7]) out += `<span class="tok-var">${tok}</span>`;
      else if (m[8]) out += `<span class="tok-number">${tok}</span>`;
      else if (m[9]) out += `<span class="tok-pred">${tok}</span>`;
      else out += tok;
      last = tokenRe.lastIndex;
    }
    if (last < src.length) out += escapeHtml(src.slice(last));
    return out + (src.endsWith("\n") ? " " : "");
  }

  const LANG_KEYWORDS = {
    python: /\b(?:def|async|await|class|return|import|from|as|if|elif|else|for|while|try|except|finally|with|pass|raise|yield|lambda|in|is|not|and|or|None|True|False)\b/,
    rust: /\b(?:pub|fn|let|mut|struct|enum|impl|trait|use|mod|match|if|else|for|while|loop|return|async|await|unsafe|where|type|const|static|ref|move|in|as|true|false)\b/,
    typescript: /\b(?:export|import|from|async|await|function|const|let|var|return|if|else|for|while|try|catch|finally|throw|class|interface|type|extends|implements|new|typeof|in|of|true|false|null|undefined|void)\b/,
    go: /\b(?:package|import|func|type|struct|interface|return|if|else|for|range|switch|case|default|defer|go|chan|select|var|const|map|nil|true|false|err)\b/,
    bash: /\b(?:if|then|elif|else|fi|for|while|until|do|done|case|esac|in|function|local|return|exit|export|readonly|set|shift|source|trap)\b/,
  };

  function highlightCode(src, lang) {
    const isPy = lang === "python";
    // In a script `$#` and `x#y` begin no comment.
    const commentPart = lang === "bash" ? "((?<![^\\s;])#[^\\n]*)" : isPy ? "(#[^\\n]*)" : "(\\/\\/[^\\n]*|\\/\\*[\\s\\S]*?\\*\\/)";
    const stringPart = "(\"(?:\\\\.|[^\"\\\\])*\"|'(?:\\\\.|[^'\\\\])*'|`(?:\\\\.|[^`\\\\])*`)";
    const kwSource = (LANG_KEYWORDS[lang] || LANG_KEYWORDS.python).source;
    const typePart = "(\\b(?:Option|Result|Vec|String|Promise|Context|Exception|BaseException|ValueError|ConnectionError|str|int|float|bool|u16|u32|i32|usize|string|number|error)\\b)";
    const numPart = "(\\b\\d+(?:\\.\\d+)?\\b)";
    const callPart = "(\\b[A-Za-z_][A-Za-z0-9_]*(?=\\())";
    const tokenRe = new RegExp(`${commentPart}|${stringPart}|(${kwSource})|${typePart}|${numPart}|${callPart}`, "g");

    let out = "";
    let last = 0;
    let m;
    while ((m = tokenRe.exec(src)) !== null) {
      if (m.index > last) out += escapeHtml(src.slice(last, m.index));
      const tok = escapeHtml(m[0]);
      if (m[1]) out += `<span class="tok-comment">${tok}</span>`;
      else if (m[2]) out += `<span class="tok-string">${tok}</span>`;
      else if (m[3]) out += `<span class="tok-keyword">${tok}</span>`;
      else if (m[4]) out += `<span class="tok-type">${tok}</span>`;
      else if (m[5]) out += `<span class="tok-number">${tok}</span>`;
      else if (m[6]) out += `<span class="tok-pred">${tok}</span>`;
      else out += tok;
      last = tokenRe.lastIndex;
    }
    if (last < src.length) out += escapeHtml(src.slice(last));
    return out + (src.endsWith("\n") ? " " : "");
  }

  /* =========================================================================
   * Editor Rendering, Line Markers & Scroll Sync
   * ========================================================================= */

  function renderEditor(kind) {
    const isCode = kind === "code";
    const textarea = isCode ? dom.codeEditor : dom.ruleEditor;
    const highlight = isCode ? dom.codeHighlight : dom.ruleHighlight;
    const gutter = isCode ? dom.codeGutter : dom.ruleGutter;
    const bandLayer = isCode ? dom.codeLineHighlights : dom.ruleLineHighlights;
    const statsEl = isCode ? dom.codeStats : dom.ruleStats;

    const text = textarea.value;
    highlight.innerHTML = isCode ? highlightCode(text, state.language) : highlightLp(text);

    const lines = text.split("\n");
    const lineCount = lines.length;
    const byteCount = new TextEncoder().encode(text).length;
    statsEl.textContent = `${lineCount} line${lineCount === 1 ? "" : "s"} · ${byteCount} B`;

    const markers = new Map();
    if (isCode && state.lastResult && state.lastResult.ok) {
      for (const f of state.lastResult.findings || []) {
        if (f.line) {
          const prev = markers.get(f.line);
          if (prev !== "error") markers.set(f.line, f.severity === "warn" ? "warn" : "error");
        }
      }
      for (const pe of state.lastResult.parse_errors || []) {
        const ln = extractRuleErrorLine(pe);
        if (ln) markers.set(ln, "error");
      }
    } else if (!isCode && state.lastResult && state.lastResult.rule_error) {
      const ln = extractRuleErrorLine(state.lastResult.rule_error);
      if (ln) markers.set(ln, "error");
    }

    let gutterHtml = "";
    for (let i = 1; i <= lineCount; i++) {
      const sev = markers.get(i);
      const cls = sev ? `gutter-line has-${sev}` : "gutter-line";
      const dot = sev ? `<span class="gutter-marker"></span>` : "";
      gutterHtml += `<div class="${cls}">${dot}<span>${i}</span></div>`;
    }
    gutter.innerHTML = gutterHtml;

    const lineHeight = 21;
    bandLayer.textContent = "";
    markers.forEach((sev, ln) => {
      if (ln >= 1 && ln <= lineCount) {
        const band = document.createElement("div");
        band.className = `line-band band-${sev}`;
        band.style.top = `${(ln - 1) * lineHeight}px`;
        bandLayer.appendChild(band);
      }
    });
    if (isCode && state.focusedCodeLine && state.focusedCodeLine <= lineCount) {
      const band = document.createElement("div");
      band.className = "line-band band-focus";
      band.style.top = `${(state.focusedCodeLine - 1) * lineHeight}px`;
      bandLayer.appendChild(band);
    }

    syncEditorScroll(kind);
    updateCursor(kind);
  }

  function syncEditorScroll(kind) {
    const isCode = kind === "code";
    const textarea = isCode ? dom.codeEditor : dom.ruleEditor;
    const backdrop = isCode ? dom.codeBackdrop : dom.ruleBackdrop;
    const gutter = isCode ? dom.codeGutter : dom.ruleGutter;
    const bandLayer = isCode ? dom.codeLineHighlights : dom.ruleLineHighlights;

    backdrop.scrollTop = textarea.scrollTop;
    backdrop.scrollLeft = textarea.scrollLeft;
    gutter.scrollTop = textarea.scrollTop;
    bandLayer.style.transform = `translateY(${-textarea.scrollTop}px)`;
  }

  function updateCursor(kind) {
    const isCode = kind === "code";
    const textarea = isCode ? dom.codeEditor : dom.ruleEditor;
    const cursorEl = isCode ? dom.codeCursor : dom.ruleCursor;
    const pos = textarea.selectionStart || 0;
    const before = textarea.value.slice(0, pos);
    const lines = before.split("\n");
    const ln = lines.length;
    const col = lines[lines.length - 1].length + 1;
    cursorEl.textContent = `Ln ${ln}, Col ${col}`;
  }

  function jumpToCodeLine(lineNum) {
    if (!lineNum || lineNum < 1) return;
    const lines = dom.codeEditor.value.split("\n");
    const clamped = Math.min(lineNum, lines.length);
    state.focusedCodeLine = clamped;
    let offset = 0;
    for (let i = 0; i < clamped - 1; i++) {
      offset += lines[i].length + 1;
    }
    dom.codeEditor.focus();
    dom.codeEditor.setSelectionRange(offset, offset + lines[clamped - 1].length);
    const targetScroll = Math.max(0, (clamped - 4) * 21);
    dom.codeEditor.scrollTop = targetScroll;
    renderEditor("code");
  }

  function handleEditorKeydown(e, kind) {
    const textarea = e.target;
    if (e.key === "Escape") {
      textarea.blur();
      return;
    }
    if (e.key === "Tab") {
      e.preventDefault();
      const start = textarea.selectionStart;
      const end = textarea.selectionEnd;
      const val = textarea.value;
      const indent = state.language === "go" && kind === "code" ? "\t" : "  ";
      if (!e.shiftKey) {
        textarea.value = val.slice(0, start) + indent + val.slice(end);
        textarea.selectionStart = textarea.selectionEnd = start + indent.length;
      } else {
        const lineStart = val.lastIndexOf("\n", start - 1) + 1;
        const linePrefix = val.slice(lineStart, start);
        if (linePrefix.startsWith(indent)) {
          textarea.value = val.slice(0, lineStart) + val.slice(lineStart + indent.length);
          textarea.selectionStart = Math.max(lineStart, start - indent.length);
          textarea.selectionEnd = Math.max(lineStart, end - indent.length);
        }
      }
      onEditorMutated(kind);
    }
  }

  /* =========================================================================
   * State Accessors & Variant Switching
   * ========================================================================= */

  function getActiveCode() {
    return state.activeVariant === "bad" ? state.badCode : state.goodCode;
  }

  function setActiveCode(text) {
    if (state.activeVariant === "bad") state.badCode = text;
    else state.goodCode = text;
  }

  function getActiveExpected() {
    return state.expectedByVariant[state.activeVariant] || "any";
  }

  function setActiveExpected(expected) {
    state.expectedByVariant[state.activeVariant] = expected;
    syncExpectedUI();
  }

  function syncExpectedUI() {
    const active = getActiveExpected();
    document.querySelectorAll(".seg-btn").forEach((btn) => {
      btn.setAttribute("aria-checked", btn.dataset.expected === active ? "true" : "false");
    });
  }

  function syncVariantTabsUI() {
    const isBad = state.activeVariant === "bad";
    dom.tabBad.classList.toggle("is-active", isBad);
    dom.tabBad.setAttribute("aria-selected", isBad ? "true" : "false");
    dom.tabGood.classList.toggle("is-active", !isBad);
    dom.tabGood.setAttribute("aria-selected", !isBad ? "true" : "false");
  }

  function switchVariant(variant) {
    if (variant !== "bad" && variant !== "good") return;
    if (state.activeVariant === variant) return;
    setActiveCode(dom.codeEditor.value);
    state.activeVariant = variant;
    state.focusedCodeLine = null;
    dom.codeEditor.value = getActiveCode();
    syncVariantTabsUI();
    syncExpectedUI();
    renderEditor("code");
    evaluateNow().catch(reportError);
  }

  function onEditorMutated(kind) {
    if (kind === "code") {
      state.focusedCodeLine = null;
      setActiveCode(dom.codeEditor.value);
    } else {
      state.rule = dom.ruleEditor.value;
      dom.ruleIdBadge.textContent = extractRuleId(state.rule);
    }
    renderEditor(kind);
    if (state.autorun) {
      scheduleEvaluate();
    }
  }

  function scheduleEvaluate() {
    clearTimeout(state.debounceTimer);
    state.debounceTimer = setTimeout(() => {
      evaluateNow().catch(reportError);
    }, 260);
  }

  /* =========================================================================
   * API Calls (POST-only JSON to local loopback server)
   * ========================================================================= */

  async function postJson(endpoint, body) {
    const res = await fetch(endpoint, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
      credentials: "same-origin",
    });
    const data = await res.json().catch(() => ({ ok: false, error: `HTTP ${res.status}` }));
    if (!res.ok && data.ok !== false) {
      return { ok: false, error: data.error || `HTTP ${res.status}` };
    }
    return data;
  }

  function setVerdictPill(cls, text) {
    dom.verdictPill.className = `verdict-pill ${cls}`;
    dom.verdictPillText.textContent = text;
  }

  function reportError(error) {
    setVerdictPill("status-error", "Error");
    showToast(error.message || "Unable to run grasp");
  }

  async function evaluateNow() {
    clearTimeout(state.debounceTimer);
    const seq = ++state.evalSeq;
    setVerdictPill("status-running", "Checking…");

    const payload = {
      language: state.language,
      filename: dom.filenameInput.value.trim() || DEFAULT_FILENAMES[state.language],
      code: getActiveCode(),
      rule: state.rule,
      include_facts: true,
      expected: getActiveExpected(),
    };

    try {
      const result = await postJson("/api/evaluate", payload);
      if (seq !== state.evalSeq) return;
      state.lastResult = result;
      renderEvaluation(result);
    } catch (err) {
      if (seq !== state.evalSeq) return;
      const fallback = { ok: false, error: `Network error: ${err.message}` };
      state.lastResult = fallback;
      renderEvaluation(fallback);
    }
  }

  async function runFixtureTests(targetEl) {
    const exportId = targetEl === "export" ? dom.exportRuleId.value : "";
    const ruleId = ruleSlug(exportId || extractRuleId(state.rule));
    const goodSlug = state.goodSlug;
    const badSlug = state.badSlug;
    const filename = dom.filenameInput.value.trim() || DEFAULT_FILENAMES[state.language];

    dom.badgeTest.textContent = "…";
    if (targetEl === "export") {
      dom.exportVerifyStatus.textContent = "Running grasp test…";
    } else {
      dom.testOutputCard.className = "test-output-card";
      dom.testOutputCard.innerHTML = `<p class="empty-muted">Running real <code>grasp test</code> on good and bad fixtures…</p>`;
    }

    const res = await postJson("/api/test-fixtures", {
      language: state.language,
      filename,
      rule: state.rule,
      good_code: state.goodCode,
      bad_code: state.badCode,
      rule_id: ruleId,
      good_name: goodSlug,
      bad_name: badSlug,
    }).catch(err => ({ ok: false, error: err.message }));
    state.lastTestResult = res;

    if (!res.ok) {
      dom.badgeTest.textContent = "ERR";
      const errMsg = res.error || "grasp test failed";
      if (targetEl === "export") {
        dom.exportVerifyStatus.textContent = `Error: ${errMsg}`;
      }
      dom.testOutputCard.className = "test-output-card is-fail";
      dom.testOutputCard.innerHTML = `<strong class="test-status-fail">grasp test error</strong><pre class="test-output-pre">${escapeHtml(errMsg)}</pre>`;
      return res;
    }

    const passed = Boolean(res.passed);
    dom.badgeTest.textContent = passed ? "PASS" : "FAIL";
    const summaryText = res.output || res.stderr || (passed ? "Passed" : "Failed");

    if (targetEl === "export") {
      dom.exportVerifyStatus.textContent = passed ? `✓ ${summaryText}` : `✗ ${summaryText}`;
    }

    dom.testOutputCard.className = `test-output-card ${passed ? "is-pass" : "is-fail"}`;
    const heading = passed
      ? `<strong class="test-status-pass">✓ grasp test passed</strong>`
      : `<strong class="test-status-fail">✗ grasp test failed (exit ${res.exit_code})</strong>`;
    const combined = [res.output, res.stderr].filter(Boolean).join("\n");
    dom.testOutputCard.innerHTML = `${heading}<pre class="test-output-pre">${escapeHtml(combined)}</pre>`;
    return res;
  }

  /* =========================================================================
   * Rendering Findings, Verdict & Extracted Facts
   * ========================================================================= */

  function renderEvaluation(result) {
    if (!result.ok) {
      setVerdictPill("status-error", "Request Error");
      dom.badgeFindings.textContent = "!";
      dom.verdictBanner.className = "verdict-banner is-error";
      dom.verdictBanner.innerHTML = `<span><strong>Evaluation Error:</strong> ${escapeHtml(result.error || "Unknown error")}</span>`;
      dom.diagnosticsBox.hidden = true;
      dom.findingsList.innerHTML = "";
      renderEditor("code");
      renderEditor("rule");
      return;
    }

    const findings = result.findings || [];
    const facts = result.facts || [];
    const verdict = result.verdict || { expected: "any", actual: result.status, matched: true };
    const scopeEntries = Object.entries(result.scope || {});
    const totalScope = scopeEntries.reduce((acc, [, n]) => acc + Number(n || 0), 0);

    dom.badgeFindings.textContent = String(findings.length);
    dom.badgeFacts.textContent = String(facts.length);
    dom.ruleIdBadge.textContent = extractRuleId(state.rule);
    dom.ruleScopeBadge.textContent = scopeEntries.length ? `scope: ${totalScope}` : "scope: 0";

    const t = result.timings || {};
    const totalMs = (((t.parse || 0) + (t.facts || 0) + (t.rules || 0) + (t.read || 0)) * 1000).toFixed(1);
    dom.metaTiming.textContent = `${totalMs} ms · ${t.n_facts ?? facts.length} facts · exit ${result.exit_code}`;

    // Top verdict pill + banner
    const actualLabel = verdict.actual.toUpperCase();
    const expectedLabel = verdict.expected.toUpperCase();
    if (verdict.actual === "error") {
      setVerdictPill("status-error", "Rule / Parse Error");
      dom.verdictBanner.className = "verdict-banner is-error";
      dom.verdictBanner.innerHTML = `<span><strong>${actualLabel}</strong> · Fix the rule or snippet diagnostics below.</span><span class="mono-meta">exit ${result.exit_code}</span>`;
    } else if (verdict.expected === "any") {
      const pillCls = verdict.actual === "fail" ? "status-mismatch" : verdict.actual === "warn" ? "status-warn" : "status-match";
      setVerdictPill(pillCls, `Result: ${actualLabel}`);
      dom.verdictBanner.className = `verdict-banner ${verdict.actual === "warn" ? "is-warn" : ""}`;
      dom.verdictBanner.innerHTML = `<span><strong>Observed ${actualLabel}</strong> · ${findings.length} finding${findings.length === 1 ? "" : "s"} in <code>${escapeHtml(state.activeVariant)}</code> snippet.</span><span class="mono-meta">Expected: ANY</span>`;
    } else if (verdict.matched) {
      setVerdictPill("status-match", `Match · ${actualLabel}`);
      dom.verdictBanner.className = "verdict-banner is-match";
      dom.verdictBanner.innerHTML = `<span><strong>Verdict matched</strong> · Expected <code>${expectedLabel}</code> and got <code>${actualLabel}</code> (${findings.length} finding${findings.length === 1 ? "" : "s"}).</span><span class="mono-meta">exit ${result.exit_code}</span>`;
    } else {
      setVerdictPill("status-mismatch", `Mismatch · Got ${actualLabel}`);
      dom.verdictBanner.className = "verdict-banner is-mismatch";
      dom.verdictBanner.innerHTML = `<span><strong>Verdict mismatch</strong> · Expected <code>${expectedLabel}</code>, but got <code>${actualLabel}</code> (${findings.length} finding${findings.length === 1 ? "" : "s"}).</span><span class="mono-meta">exit ${result.exit_code}</span>`;
    }

    // Diagnostics (rule_error, vacuous, parse_errors, warnings)
    const diagBlocks = [];
    if (result.rule_error) {
      diagBlocks.push(`<div><h3 class="diagnostics-title">Rule Error</h3><pre class="diagnostics-pre">${escapeHtml(result.rule_error)}</pre></div>`);
    }
    if ((result.parse_errors || []).length) {
      diagBlocks.push(`<div><h3 class="diagnostics-title">Source Parse Error</h3><pre class="diagnostics-pre">${escapeHtml(result.parse_errors.join("\n"))}</pre></div>`);
    }
    if ((result.vacuous || []).length) {
      diagBlocks.push(`<div><h3 class="diagnostics-title">Vacuous Scope</h3><pre class="diagnostics-pre">Rule(s) matched 0 items in scope/2: ${escapeHtml(result.vacuous.join(", "))}\nHint: check that scope(Id, X) matches your snippet's language/module facts.</pre></div>`);
    }
    if ((result.warnings || []).length) {
      diagBlocks.push(`<div><h3 class="diagnostics-title">Engine Warnings</h3><pre class="diagnostics-pre">${escapeHtml(result.warnings.join("\n"))}</pre></div>`);
    }

    if (diagBlocks.length) {
      dom.diagnosticsBox.hidden = false;
      dom.diagnosticsBox.innerHTML = diagBlocks.join("");
    } else {
      dom.diagnosticsBox.hidden = true;
      dom.diagnosticsBox.innerHTML = "";
    }

    // Findings cards
    if (!findings.length) {
      if (!diagBlocks.length) {
        dom.findingsList.innerHTML = `
          <div class="empty-state">
            <strong>0 findings — Clean pass</strong>
            <span>No violations reported for the <code>${escapeHtml(state.activeVariant)}</code> snippet (${totalScope} item${totalScope === 1 ? "" : "s"} inspected).</span>
          </div>`;
      } else {
        dom.findingsList.innerHTML = "";
      }
    } else {
      dom.findingsList.innerHTML = findings.map((f) => {
        const sev = f.severity === "warn" ? "warn" : "error";
        const loc = `${f.path || state.filename}:${f.line || 1}`;
        return `
          <article class="finding-card sev-${sev}">
            <div class="finding-head">
              <div class="finding-title-wrap">
                <span class="sev-badge sev-${sev}">${escapeHtml(sev)}</span>
                <span class="finding-rule-id">[${escapeHtml(f.rule || "")}]</span>
                <span class="finding-title">${escapeHtml(f.title || "")}</span>
              </div>
              <button type="button" class="loc-btn" data-jump-line="${Number(f.line || 1)}" title="Jump to line in snippet editor">${escapeHtml(loc)}</button>
            </div>
            ${f.snippet ? `<pre class="finding-snippet">${escapeHtml(f.snippet)}</pre>` : ""}
            <div class="finding-meta">
              ${f.subject ? `<div><span class="finding-meta-label">subject</span><code>${escapeHtml(f.subject)}</code></div>` : ""}
              ${f.why ? `<div><span class="finding-meta-label">why</span>${escapeHtml(f.why)}</div>` : ""}
              ${f.fix ? `<div><span class="finding-meta-label">fix</span>${escapeHtml(f.fix)}</div>` : ""}
            </div>
          </article>`;
      }).join("");
    }

    renderFacts();
    renderEditor("code");
    renderEditor("rule");
  }

  function renderFacts() {
    const allFacts = (state.lastResult && state.lastResult.facts) || [];
    const visibleBase = state.showLexicalFacts
      ? allFacts
      : allFacts.filter((f) => !LEXICAL_PREDICATES.has(f.predicate));

    // Build predicate chips
    const counts = new Map();
    for (const f of visibleBase) {
      counts.set(f.predicate, (counts.get(f.predicate) || 0) + 1);
    }
    const preds = Array.from(counts.keys()).sort((a, b) => {
      const ia = PRIORITY_PREDICATES.indexOf(a);
      const ib = PRIORITY_PREDICATES.indexOf(b);
      if (ia !== -1 || ib !== -1) {
        return (ia === -1 ? 999 : ia) - (ib === -1 ? 999 : ib);
      }
      return a.localeCompare(b);
    });

    if (state.selectedPredicate !== "all" && !counts.has(state.selectedPredicate)) {
      state.selectedPredicate = "all";
    }

    const chipsHtml = [
      `<button type="button" class="chip ${state.selectedPredicate === "all" ? "is-active" : ""}" data-pred="all">all (${visibleBase.length})</button>`,
      ...preds.map((p) => (
        `<button type="button" class="chip ${state.selectedPredicate === p ? "is-active" : ""}" data-pred="${escapeHtml(p)}">${escapeHtml(p)} (${counts.get(p)})</button>`
      )),
    ].join("");
    dom.factsChips.innerHTML = chipsHtml;

    const q = state.factsFilter.trim().toLowerCase();
    const filtered = visibleBase.filter((f) => {
      if (state.selectedPredicate !== "all" && f.predicate !== state.selectedPredicate) return false;
      if (q && !f.raw.toLowerCase().includes(q)) return false;
      return true;
    });

    const truncNote = state.lastResult && state.lastResult.facts_truncated ? " (capped)" : "";
    dom.factsShowing.textContent = `Showing ${filtered.length} of ${allFacts.length}${truncNote}`;

    if (!filtered.length) {
      const errMsg = state.lastResult && state.lastResult.facts_error;
      dom.factsList.innerHTML = `<div class="empty-state">${
        errMsg ? escapeHtml(errMsg) : "No extracted facts match the current filter."
      }</div>`;
      return;
    }

    dom.factsList.innerHTML = filtered.map((f, idx) => `
      <div class="fact-row">
        <div class="fact-expr">
          <span class="fact-pred">${escapeHtml(f.predicate)}</span><span class="fact-args">(${escapeHtml(f.args)}).</span>
        </div>
        <div class="fact-actions">
          ${f.line ? `<button type="button" class="fact-mini-btn" data-jump-line="${f.line}" title="Highlight line ${f.line}">L${f.line}</button>` : ""}
          <button type="button" class="fact-mini-btn" data-copy-fact="${idx}" title="Copy fact to clipboard">Copy</button>
        </div>
      </div>`).join("");

    // Cache filtered list for copy lookup
    dom.factsList._filtered = filtered;
  }

  /* =========================================================================
   * URL Fragment Sharing (#s=...)
   * ========================================================================= */

  function bytesToBase64Url(bytes) {
    let bin = "";
    for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
    return btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  }

  function base64UrlToBytes(str) {
    const padded = str.replace(/-/g, "+").replace(/_/g, "/") + "===".slice((str.length + 3) % 4);
    const bin = atob(padded);
    const out = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
    return out;
  }

  async function encodeShareState(obj) {
    const jsonBytes = new TextEncoder().encode(JSON.stringify(obj));
    if (typeof CompressionStream !== "undefined") {
      try {
        const cs = new CompressionStream("deflate-raw");
        const writer = cs.writable.getWriter();
        writer.write(jsonBytes);
        writer.close();
        const compressed = new Uint8Array(await new Response(cs.readable).arrayBuffer());
        return "z." + bytesToBase64Url(compressed);
      } catch (_e) {
        // Fall through to plain base64url
      }
    }
    return "p." + bytesToBase64Url(jsonBytes);
  }

  async function decodeShareState(hash) {
    if (!hash || !hash.startsWith("#s=")) return null;
    const raw = hash.slice(3);
    if (raw.length > 65_536) return null;
    try {
      let jsonBytes;
      if (raw.startsWith("z.") && typeof DecompressionStream !== "undefined") {
        const compressed = base64UrlToBytes(raw.slice(2));
        const ds = new DecompressionStream("deflate-raw");
        const writer = ds.writable.getWriter();
        writer.write(compressed);
        writer.close();
        jsonBytes = new Uint8Array(await new Response(ds.readable).arrayBuffer());
      } else if (raw.startsWith("p.")) {
        jsonBytes = base64UrlToBytes(raw.slice(2));
      } else {
        return null;
      }
      const parsed = JSON.parse(new TextDecoder().decode(jsonBytes));
      if (!parsed || typeof parsed !== "object") return null;
      return parsed;
    } catch (_e) {
      return null;
    }
  }

  async function shareCurrentState() {
    const snapshot = {
      v: 1,
      lang: state.language,
      file: dom.filenameInput.value.trim() || DEFAULT_FILENAMES[state.language],
      rule: state.rule,
      bad: state.badCode,
      good: state.goodCode,
      tab: state.activeVariant,
      exp: state.expectedByVariant,
      gs: state.goodSlug,
      bs: state.badSlug,
    };
    const encoded = await encodeShareState(snapshot);
    const url = `${window.location.origin}${window.location.pathname}#s=${encoded}`;
    window.history.replaceState(null, "", `#s=${encoded}`);
    try {
      await navigator.clipboard.writeText(url);
      showToast(`Share URL copied to clipboard (${url.length} chars)`);
    } catch (_e) {
      showToast("URL fragment updated — copy from the address bar");
    }
  }

  /* =========================================================================
   * Zero-Dependency Client-Side ZIP Builder & Contribution Exporter
   * ========================================================================= */

  const CRC_TABLE = (() => {
    const table = new Uint32Array(256);
    for (let n = 0; n < 256; n++) {
      let c = n;
      for (let k = 0; k < 8; k++) {
        c = (c & 1) ? (0xEDB88320 ^ (c >>> 1)) : (c >>> 1);
      }
      table[n] = c >>> 0;
    }
    return table;
  })();

  function crc32(bytes) {
    let crc = 0xFFFFFFFF;
    for (let i = 0; i < bytes.length; i++) {
      crc = CRC_TABLE[(crc ^ bytes[i]) & 0xFF] ^ (crc >>> 8);
    }
    return (crc ^ 0xFFFFFFFF) >>> 0;
  }

  function buildStoredZip(files) {
    const enc = new TextEncoder();
    const localParts = [];
    const centralParts = [];
    let offset = 0;

    for (const file of files) {
      const nameBytes = enc.encode(file.path);
      const dataBytes = enc.encode(file.content);
      const sum = crc32(dataBytes);

      const localHeader = new ArrayBuffer(30 + nameBytes.length);
      const lv = new DataView(localHeader);
      lv.setUint32(0, 0x04034B50, true);
      lv.setUint16(4, 20, true);
      lv.setUint16(6, 0x0800, true); // UTF-8
      lv.setUint16(8, 0, true);      // STORE
      lv.setUint16(10, 0, true);
      lv.setUint16(12, 0, true);
      lv.setUint32(14, sum, true);
      lv.setUint32(18, dataBytes.length, true);
      lv.setUint32(22, dataBytes.length, true);
      lv.setUint16(26, nameBytes.length, true);
      lv.setUint16(28, 0, true);
      new Uint8Array(localHeader, 30).set(nameBytes);

      localParts.push(new Uint8Array(localHeader), dataBytes);

      const centralHeader = new ArrayBuffer(46 + nameBytes.length);
      const cv = new DataView(centralHeader);
      cv.setUint32(0, 0x02014B50, true);
      cv.setUint16(4, 20, true);
      cv.setUint16(6, 20, true);
      cv.setUint16(8, 0x0800, true);
      cv.setUint16(10, 0, true);
      cv.setUint16(12, 0, true);
      cv.setUint16(14, 0, true);
      cv.setUint32(16, sum, true);
      cv.setUint32(20, dataBytes.length, true);
      cv.setUint32(24, dataBytes.length, true);
      cv.setUint16(28, nameBytes.length, true);
      cv.setUint16(30, 0, true);
      cv.setUint16(32, 0, true);
      cv.setUint16(34, 0, true);
      cv.setUint16(36, 0, true);
      cv.setUint32(38, 0, true);
      cv.setUint32(42, offset, true);
      new Uint8Array(centralHeader, 46).set(nameBytes);

      centralParts.push(new Uint8Array(centralHeader));
      offset += 30 + nameBytes.length + dataBytes.length;
    }

    const centralSize = centralParts.reduce((s, p) => s + p.length, 0);
    const eocd = new ArrayBuffer(22);
    const ev = new DataView(eocd);
    ev.setUint32(0, 0x06054B50, true);
    ev.setUint16(4, 0, true);
    ev.setUint16(6, 0, true);
    ev.setUint16(8, files.length, true);
    ev.setUint16(10, files.length, true);
    ev.setUint32(12, centralSize, true);
    ev.setUint32(16, offset, true);
    ev.setUint16(20, 0, true);

    return new Blob([...localParts, ...centralParts, new Uint8Array(eocd)], { type: "application/zip" });
  }

  function getExportBundle() {
    const ruleId = ruleSlug(dom.exportRuleId.value || extractRuleId(state.rule));
    const goodSlug = slugify(dom.exportGoodSlug.value || state.goodSlug, "compliant");
    const badSlug = slugify(dom.exportBadSlug.value || state.badSlug, "violation");
    const filename = dom.filenameInput.value.trim() || DEFAULT_FILENAMES[state.language];
    const baseName = filename.split("/").pop() || filename;
    return {
      ruleId,
      goodSlug,
      badSlug,
      filename,
      baseName,
      files: {
        rule: { path: `.grasp/${ruleId}.lp`, downloadName: `${ruleId}.lp`, content: state.rule },
        good: { path: `.grasp/fixtures/${ruleId}/good-${goodSlug}/${filename}`, downloadName: `good-${goodSlug}-${baseName}`, content: state.goodCode },
        bad: { path: `.grasp/fixtures/${ruleId}/bad-${badSlug}/${filename}`, downloadName: `bad-${badSlug}-${baseName}`, content: state.badCode },
      },
    };
  }

  function updateExportPreview() {
    const b = getExportBundle();
    dom.exportPathRule.textContent = b.files.rule.path;
    dom.exportPathGood.textContent = b.files.good.path;
    dom.exportPathBad.textContent = b.files.bad.path;
    dom.exportTreePreview.textContent = [
      ".grasp/",
      `├── ${b.ruleId}.lp`,
      "└── fixtures/",
      `    └── ${b.ruleId}/`,
      `        ├── good-${b.goodSlug}/`,
      `        │   └── ${b.filename}`,
      `        └── bad-${b.badSlug}/`,
      `            └── ${b.filename}`,
    ].join("\n");
  }

  function triggerDownload(filename, blobOrText) {
    const blob = blobOrText instanceof Blob ? blobOrText : new Blob([blobOrText], { type: "text/plain;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = filename;
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  }

  function openExportModal() {
    // Shared fragments can set the filename. Apply the server's path limits
    // before creating any file names for an offline archive.
    const name = dom.filenameInput.value.trim() || DEFAULT_FILENAMES[state.language];
    const parts = name.split("/");
    if (!/^[A-Za-z0-9_][A-Za-z0-9_./-]{0,79}$/.test(name) ||
        !/\.(py|rs|tsx?|jsx?|mjs|cjs|go|sh|bash|bats)$/i.test(name) ||
        parts.length > 4 || parts.some(p => !p || p.startsWith("."))) {
      dom.filenameInput.focus();
      showToast("Use a relative source path, for example src/cart.py");
      return;
    }
    state.previousFocus = document.activeElement;
    dom.exportRuleId.value = extractRuleId(state.rule);
    dom.exportGoodSlug.value = state.goodSlug;
    dom.exportBadSlug.value = state.badSlug;
    dom.exportVerifyStatus.textContent = "Not verified yet";
    updateExportPreview();
    dom.exportModal.hidden = false;
    dom.exportRuleId.focus();
  }

  function closeExportModal() {
    dom.exportModal.hidden = true;
    if (state.previousFocus && typeof state.previousFocus.focus === "function") {
      state.previousFocus.focus();
    }
  }

  /* =========================================================================
   * Loading Examples & Bootstrapping
   * ========================================================================= */

  function loadExample(example, evaluate = true) {
    state.currentExampleId = example.id;
    state.language = example.language;
    state.filename = example.filename;
    state.badCode = example.bad;
    state.goodCode = example.good;
    state.rule = example.rule;
    state.activeVariant = "bad";
    state.expectedByVariant = {
      bad: example.expected_bad || "fail",
      good: "pass",
    };
    state.goodSlug = example.good_slug || "compliant";
    state.badSlug = example.bad_slug || "violation";
    state.focusedCodeLine = null;

    dom.exampleSelect.value = example.id;
    dom.langSelect.value = state.language;
    dom.filenameInput.value = state.filename;
    dom.codeEditor.value = getActiveCode();
    dom.ruleEditor.value = state.rule;
    dom.ruleIdBadge.textContent = extractRuleId(state.rule);

    syncVariantTabsUI();
    syncExpectedUI();
    renderEditor("code");
    renderEditor("rule");

    if (evaluate) evaluateNow().catch(reportError);
  }

  function switchInspectorPanel(panelName) {
    state.activePanel = panelName;
    document.querySelectorAll(".itab").forEach((tab) => {
      const active = tab.dataset.panel === panelName;
      tab.classList.toggle("is-active", active);
      tab.setAttribute("aria-selected", active ? "true" : "false");
    });
    ["findings", "facts", "test"].forEach((name) => {
      const el = $(`panel-${name}`);
      const active = name === panelName;
      el.hidden = !active;
      el.classList.toggle("is-active", active);
    });
  }

  function insertFactSnippet(snippet) {
    if (!snippet) return;
    const ta = dom.ruleEditor;
    const start = ta.selectionStart ?? ta.value.length;
    const end = ta.selectionEnd ?? ta.value.length;
    ta.value = ta.value.slice(0, start) + snippet + ta.value.slice(end);
    ta.focus();
    ta.selectionStart = ta.selectionEnd = start + snippet.length;
    onEditorMutated("rule");
  }

  function bindEvents() {
    dom.exampleSelect.addEventListener("change", () => {
      const ex = state.examples.find((item) => item.id === dom.exampleSelect.value);
      if (ex) {
        loadExample(ex, true);
        showToast(`Loaded example: ${ex.name}`);
      }
    });

    dom.tabBad.addEventListener("click", () => switchVariant("bad"));
    dom.tabGood.addEventListener("click", () => switchVariant("good"));

    dom.langSelect.addEventListener("change", () => {
      state.language = dom.langSelect.value;
      dom.filenameInput.value = DEFAULT_FILENAMES[state.language] || "app.py";
      state.filename = dom.filenameInput.value;
      renderEditor("code");
      if (state.autorun) scheduleEvaluate();
    });

    dom.filenameInput.addEventListener("input", () => {
      state.filename = dom.filenameInput.value;
      if (state.autorun) scheduleEvaluate();
    });

    document.querySelectorAll(".seg-btn").forEach((btn) => {
      btn.addEventListener("click", () => {
        setActiveExpected(btn.dataset.expected);
        evaluateNow().catch(reportError);
      });
    });

    dom.autorunToggle.addEventListener("change", () => {
      state.autorun = dom.autorunToggle.checked;
      if (state.autorun) evaluateNow().catch(reportError);
      else clearTimeout(state.debounceTimer);
    });

    dom.btnRun.addEventListener("click", () => evaluateNow().catch(reportError));
    dom.btnTest.addEventListener("click", () => {
      switchInspectorPanel("test");
      runFixtureTests("panel").catch(reportError);
    });
    dom.btnRunTestPanel.addEventListener("click", () => runFixtureTests("panel").catch(reportError));
    dom.btnShare.addEventListener("click", () => shareCurrentState());
    dom.btnExport.addEventListener("click", () => openExportModal());

    dom.btnReset.addEventListener("click", () => {
      const ex = state.examples.find((item) => item.id === state.currentExampleId) || state.examples[0];
      if (ex) {
        loadExample(ex, true);
        showToast("Reset to example defaults");
      }
    });

    dom.insertFactSelect.addEventListener("change", () => {
      const val = dom.insertFactSelect.value;
      dom.insertFactSelect.value = "";
      if (val) insertFactSnippet(val);
    });

    // Code & Rule editor events
    dom.codeEditor.addEventListener("input", () => onEditorMutated("code"));
    dom.codeEditor.addEventListener("scroll", () => syncEditorScroll("code"));
    dom.codeEditor.addEventListener("click", () => updateCursor("code"));
    dom.codeEditor.addEventListener("keyup", () => updateCursor("code"));
    dom.codeEditor.addEventListener("keydown", (e) => handleEditorKeydown(e, "code"));

    dom.ruleEditor.addEventListener("input", () => onEditorMutated("rule"));
    dom.ruleEditor.addEventListener("scroll", () => syncEditorScroll("rule"));
    dom.ruleEditor.addEventListener("click", () => updateCursor("rule"));
    dom.ruleEditor.addEventListener("keyup", () => updateCursor("rule"));
    dom.ruleEditor.addEventListener("keydown", (e) => handleEditorKeydown(e, "rule"));

    // Inspector tabs
    document.querySelectorAll(".itab").forEach((tab) => {
      tab.addEventListener("click", () => switchInspectorPanel(tab.dataset.panel));
    });

    // Findings & facts delegated clicks
    dom.findingsList.addEventListener("click", (e) => {
      const btn = e.target.closest("[data-jump-line]");
      if (btn) jumpToCodeLine(parseInt(btn.dataset.jumpLine, 10));
    });

    dom.factsChips.addEventListener("click", (e) => {
      const chip = e.target.closest("[data-pred]");
      if (!chip) return;
      state.selectedPredicate = chip.dataset.pred;
      renderFacts();
    });

    dom.factsFilter.addEventListener("input", () => {
      state.factsFilter = dom.factsFilter.value;
      renderFacts();
    });

    dom.showLexicalFacts.addEventListener("change", () => {
      state.showLexicalFacts = dom.showLexicalFacts.checked;
      renderFacts();
    });

    dom.factsList.addEventListener("click", async (e) => {
      const jumpBtn = e.target.closest("[data-jump-line]");
      if (jumpBtn) {
        jumpToCodeLine(parseInt(jumpBtn.dataset.jumpLine, 10));
        return;
      }
      const copyBtn = e.target.closest("[data-copy-fact]");
      if (copyBtn) {
        const list = dom.factsList._filtered || [];
        const fact = list[Number(copyBtn.dataset.copyFact)];
        if (fact) {
          try {
            await navigator.clipboard.writeText(fact.raw);
            showToast("Fact copied to clipboard");
          } catch (_e) {
            showToast(fact.raw);
          }
        }
      }
    });

    // Export modal events
    dom.btnCloseExport.addEventListener("click", closeExportModal);
    dom.exportModal.addEventListener("click", (e) => {
      if (e.target === dom.exportModal) closeExportModal();
    });
    [dom.exportRuleId, dom.exportGoodSlug, dom.exportBadSlug].forEach((inp) => {
      inp.addEventListener("input", () => {
        state.goodSlug = slugify(dom.exportGoodSlug.value, "compliant");
        state.badSlug = slugify(dom.exportBadSlug.value, "violation");
        updateExportPreview();
      });
    });

    dom.btnExportVerify.addEventListener("click", () => runFixtureTests("export").catch(reportError));

    dom.btnDownloadZip.addEventListener("click", () => {
      const b = getExportBundle();
      const blob = buildStoredZip([
        { path: b.files.rule.path, content: b.files.rule.content },
        { path: b.files.good.path, content: b.files.good.content },
        { path: b.files.bad.path, content: b.files.bad.content },
      ]);
      triggerDownload(`grasp-rule-${b.ruleId}.zip`, blob);
      showToast(`Downloaded grasp-rule-${b.ruleId}.zip`);
    });

    dom.btnCopyCli.addEventListener("click", async () => {
      const b = getExportBundle();
      const script = [
        `# Extract bundle at your repository root and verify:`,
        `unzip grasp-rule-${b.ruleId}.zip`,
        `grasp test`,
        `grasp check`,
      ].join("\n");
      try {
        await navigator.clipboard.writeText(script);
        showToast("Setup commands copied to clipboard");
      } catch (_e) {
        showToast("Could not access clipboard");
      }
    });

    dom.exportModal.addEventListener("click", async (e) => {
      const btn = e.target.closest("[data-export-action]");
      if (!btn) return;
      const b = getExportBundle();
      const item = b.files[btn.dataset.exportKind];
      if (!item) return;
      if (btn.dataset.exportAction === "download") {
        triggerDownload(item.downloadName, item.content);
        showToast(`Downloaded ${item.downloadName}`);
      } else {
        try {
          await navigator.clipboard.writeText(item.content);
          showToast(`Copied ${item.path}`);
        } catch (_e) {
          showToast("Could not access clipboard");
        }
      }
    });

    // Global keyboard shortcuts
    document.addEventListener("keydown", (e) => {
      if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
        e.preventDefault();
        evaluateNow().catch(reportError);
      } else if (e.key === "Escape" && !dom.exportModal.hidden) {
        closeExportModal();
      }
    });
  }

  async function init() {
    Object.assign(dom, {
      exampleSelect: $("example-select"),
      verdictPill: $("verdict-pill"),
      verdictPillText: $("verdict-pill-text"),
      autorunToggle: $("autorun-toggle"),
      btnRun: $("btn-run"),
      btnTest: $("btn-test"),
      btnShare: $("btn-share"),
      btnExport: $("btn-export"),
      btnReset: $("btn-reset"),
      tabBad: $("tab-bad"),
      tabGood: $("tab-good"),
      langSelect: $("lang-select"),
      filenameInput: $("filename-input"),
      codeEditor: $("code-editor"),
      codeHighlight: $("code-highlight"),
      codeBackdrop: $("code-backdrop"),
      codeGutter: $("code-gutter"),
      codeLineHighlights: $("code-line-highlights"),
      codeCursor: $("code-cursor"),
      codeStats: $("code-stats"),
      ruleEditor: $("rule-editor"),
      ruleHighlight: $("rule-highlight"),
      ruleBackdrop: $("rule-backdrop"),
      ruleGutter: $("rule-gutter"),
      ruleLineHighlights: $("rule-line-highlights"),
      ruleCursor: $("rule-cursor"),
      ruleStats: $("rule-stats"),
      ruleIdBadge: $("rule-id-badge"),
      ruleScopeBadge: $("rule-scope-badge"),
      insertFactSelect: $("insert-fact-select"),
      badgeFindings: $("badge-findings"),
      badgeFacts: $("badge-facts"),
      badgeTest: $("badge-test"),
      metaTiming: $("meta-timing"),
      metaBinary: $("meta-binary"),
      verdictBanner: $("verdict-banner"),
      diagnosticsBox: $("diagnostics-box"),
      findingsList: $("findings-list"),
      factsFilter: $("facts-filter"),
      showLexicalFacts: $("show-lexical-facts"),
      factsShowing: $("facts-showing"),
      factsChips: $("facts-chips"),
      factsList: $("facts-list"),
      btnRunTestPanel: $("btn-run-test-panel"),
      testOutputCard: $("test-output-card"),
      exportModal: $("export-modal"),
      btnCloseExport: $("btn-close-export"),
      exportRuleId: $("export-rule-id"),
      exportGoodSlug: $("export-good-slug"),
      exportBadSlug: $("export-bad-slug"),
      exportVerifyStatus: $("export-verify-status"),
      btnExportVerify: $("btn-export-verify"),
      exportTreePreview: $("export-tree-preview"),
      btnDownloadZip: $("btn-download-zip"),
      btnCopyCli: $("btn-copy-cli"),
      exportPathRule: $("export-path-rule"),
      exportPathGood: $("export-path-good"),
      exportPathBad: $("export-path-bad"),
      toast: $("toast"),
    });

    bindEvents();

    // Fetch examples catalog and server metadata in parallel
    const [examplesRes, metaRes] = await Promise.all([
      fetch("/examples.json", { credentials: "same-origin" }).then((r) => r.json()).catch(() => []),
      postJson("/api/meta", {}).catch(() => ({ ok: false })),
    ]);

    state.examples = Array.isArray(examplesRes) ? examplesRes : [];
    const langTag = { python: "PY", rust: "RS", typescript: "TS", go: "GO", bash: "SH" };
    dom.exampleSelect.innerHTML = state.examples.map((ex) => (
      `<option value="${escapeHtml(ex.id)}">[${langTag[ex.language] || ex.language}] ${escapeHtml(ex.name)}</option>`
    )).join("");

    if (metaRes && metaRes.ok && metaRes.binary_name) {
      dom.metaBinary.textContent = `${metaRes.binary_name} · loopback`;
    }

    // Check URL fragment share payload first
    const shared = await decodeShareState(window.location.hash);
    if (shared && typeof shared.rule === "string") {
      state.language = Object.hasOwn(DEFAULT_FILENAMES, shared.lang) ? shared.lang : "python";
      state.filename = typeof shared.file === "string" && shared.file ? shared.file : DEFAULT_FILENAMES[state.language];
      state.rule = shared.rule;
      state.badCode = typeof shared.bad === "string" ? shared.bad : "";
      state.goodCode = typeof shared.good === "string" ? shared.good : "";
      state.activeVariant = shared.tab === "good" ? "good" : "bad";
      if (shared.exp && typeof shared.exp === "object") {
        state.expectedByVariant = {
          bad: shared.exp.bad || "fail",
          good: shared.exp.good || "pass",
        };
      }
      state.goodSlug = slugify(shared.gs, "compliant");
      state.badSlug = slugify(shared.bs, "violation");

      dom.langSelect.value = state.language;
      dom.filenameInput.value = state.filename;
      dom.codeEditor.value = getActiveCode();
      dom.ruleEditor.value = state.rule;
      dom.ruleIdBadge.textContent = extractRuleId(state.rule);
      syncVariantTabsUI();
      syncExpectedUI();
      renderEditor("code");
      renderEditor("rule");
      evaluateNow().catch(reportError);
      showToast("Loaded shared playground state from URL");
    } else if (state.examples.length) {
      loadExample(state.examples[0], true);
    }
  }

  document.addEventListener("DOMContentLoaded", init);
})();
