# Captured-response comparison

Compare two manually captured sessions locally, without connecting to providers or reading agent settings. Supply a UTF-8 JSON file inside this repository (or a temporary directory created for this harness):

```json
{
  "questions": [
    {
      "question": "What did the agent do?",
      "withAether": { "response": "The captured answer.", "durationMs": 1200 },
      "withoutAether": { "response": "Another captured answer.", "durationMs": 900 }
    }
  ]
}
```

Each question needs both non-empty responses and their elapsed times in milliseconds, measured consistently from submission to completion. Times must be finite non-negative numbers. Include the same question and conditions for both sessions. Escape JSON string characters normally; multiline answers can use `\n`.

```sh
node scripts/compare-responses.mjs path/to/captured.json > comparison.md
node --test scripts/compare-responses.test.mjs
```

The report names the session with more whitespace-separated words and the faster session for each question, including ties and totals. Word count is only a reproducible proxy for detail, **not** a judgment of accuracy, relevance, or actual answer quality; inspect the original answers for those. The script does not measure elapsed time, capture answers, or contact external services. Input may contain sensitive information: keep it local and avoid committing real captures or reports.
