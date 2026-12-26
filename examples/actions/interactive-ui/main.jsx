import {
  Stack, Row, H1, H2, H3, Text, Pill, Link, Card, CardBody, CardHeader,
  Divider, Code, Checkbox, Button, useState, render, close,
} from "reflex/ui";

const tracks = [
  {
    name: ".NET / WPF",
    base: "ILSpy + 自建资源与调用关系索引",
    question: "按钮颜色来自哪个模板？点击时会执行哪个命令？",
    trial: "先检查普通托管 DLL。需要反复查询时，按元数据标识区分重载，索引资源字典、模板与绑定路径。",
    privateNote: "动态资源、反射与运行时 DataContext 需要另行验证。",
    options: [
      ["ILSpy / ilspycmd", "命令行", "查看单个成员与元数据。", "https://github.com/icsharpcode/ILSpy/blob/v11.3/ICSharpCode.ILSpyCmd/README.md"],
      ["ILSpy-MCP", "社区工具", "试查成员引用与跨程序集关系。", "https://github.com/cervonwong/ILSpy-MCP"],
      ["ICSharpCode.Decompiler", "程序集库", "复用解析缓存，单独处理 BAML。", "https://github.com/icsharpcode/ILSpy"],
    ],
  },
];

/** @param {{track: typeof tracks[number]}} props */
function Track({track}) {
  const [selected, setSelected] = useState(/** @type {string[]} */ ([]));
  const [details, setDetails] = useState(false);
  return <Card>
    <CardHeader>
      <Row>
        <H2>{track.name}</H2>
        <Pill tone={selected.length ? "success" : "muted"}>已选 {selected.length} / {track.options.length}</Pill>
      </Row>
      <Text>{track.question}</Text>
    </CardHeader>
    <CardBody gap={12}>
      {track.options.map(([name, category, description, href]) =>
        <Stack gap={2} key={name}>
          <Row>
            <Checkbox checked={selected.includes(name)} onChange={checked =>
              setSelected(list => checked ? [...list, name] : list.filter(item => item !== name))
            }>{name}</Checkbox>
            <Pill>{category}</Pill>
            <Link href={href}>查看文档</Link>
          </Row>
          <Text tone="muted">{description}</Text>
        </Stack>
      )}
      <Divider/>
      <Checkbox checked={details} onChange={setDetails}>显示验证思路</Checkbox>
      {details && <Stack gap={6}>
        <H3>{track.base}</H3>
        <Text>{track.trial}</Text>
        <Code>ilspycmd --help</Code>
        <Text tone="muted">{track.privateNote}</Text>
      </Stack>}
      <Button disabled={!selected.length} onClick={() => close({track: track.name, selected})}>
        确认选择
      </Button>
    </CardBody>
  </Card>;
}

/**
 * @param {Parameters<typeof render>[0]} ctx
 * @returns {Promise<{track: string, selected: string[]} | null>}
 */
export default function main(ctx) {
  return render(ctx, <Stack gap={16}>
    <H1>选择分析工具</H1>
    {tracks.map(track => <Track key={track.name} track={track}/>)}
  </Stack>, {title: "分析工具清单"});
}
