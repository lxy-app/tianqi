function shellQuote(value: string) {
  return `'${value.replaceAll("'", `'"'"'`)}'`;
}

export function buildMessagesCurl(modelName: string, origin: string) {
  const body = JSON.stringify(
    {
      model: modelName,
      max_tokens: 1024,
      messages: [{ role: 'user', content: '你好，请介绍一下自己。' }],
    },
    null,
    2,
  );
  return [
    `curl --request POST ${shellQuote(`${origin}/v1/messages`)} \\`,
    `  --header ${shellQuote('anthropic-version: 2023-06-01')} \\`,
    `  --header ${shellQuote('x-api-key: tq_sk_REPLACE_WITH_YOUR_KEY')} \\`,
    `  --header ${shellQuote('content-type: application/json')} \\`,
    `  --data ${shellQuote(body)}`,
  ].join('\n');
}
