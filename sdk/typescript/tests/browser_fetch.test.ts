import * as grpc from "@grpc/grpc-js";
import * as protoLoader from "@grpc/proto-loader";
import * as path from "node:path";
import { FetchStatus, ImauthClient, Platform } from "../src";
import {
  GrpcResponseError,
  parseFetchAttachmentResponse,
  parseFetchPageResponse,
} from "../src/grpc_wire";

const PROTO_ROOT = path.join(__dirname, "../proto");
const packageDefinition = protoLoader.loadSync(path.join(PROTO_ROOT, "imauth/v1/browser.proto"), {
  keepCase: false,
  longs: Number,
  defaults: true,
  oneofs: true,
  includeDirs: [PROTO_ROOT],
});

function browserMethod(name: string): protoLoader.MethodDefinition<object, object> {
  const service = packageDefinition["imauth.v1.BrowserService"];
  if (service === undefined || "format" in service) {
    throw new Error("Missing BrowserService package definition");
  }
  const method = service[name];
  if (method === undefined) {
    throw new Error(`Missing BrowserService method ${name}`);
  }
  return method;
}

describe("browser fetch", () => {
  it("decodes a completed attachment event with its bytes", () => {
    const method = browserMethod("FetchAttachment");
    const wire = method.responseSerialize({
      status: FetchStatus.COMPLETED,
      fileName: "sub.zip",
      content: Buffer.from([0x50, 0x4b, 3, 4]),
      httpStatus: 200,
      contentType: "application/zip",
    });

    const event = parseFetchAttachmentResponse(method.responseDeserialize(wire));

    expect(event.status).toBe(FetchStatus.COMPLETED);
    expect(event.fileName).toBe("sub.zip");
    expect([...event.content]).toEqual([0x50, 0x4b, 3, 4]);
    expect(event.html).toBe("");
  });

  it("encodes the referer and the Cineaste platform", () => {
    const method = browserMethod("FetchAttachment");
    const request = method.requestDeserialize(
      method.requestSerialize({
        platform: Platform.CINEASTE,
        url: "https://cineaste.co.kr/bbs/download.php?no=0",
        refererUrl: "https://cineaste.co.kr/bbs/board.php?wr_id=1",
      }),
    );
    expect(request).toMatchObject({
      platform: Platform.CINEASTE,
      refererUrl: "https://cineaste.co.kr/bbs/board.php?wr_id=1",
    });
  });

  it("decodes a completed page event with its HTML", () => {
    const method = browserMethod("FetchPage");
    const wire = method.responseSerialize({
      status: FetchStatus.COMPLETED,
      html: "<p>x</p>",
      title: "t",
      httpStatus: 200,
    });

    const event = parseFetchPageResponse(method.responseDeserialize(wire));

    expect(event.html).toBe("<p>x</p>");
    expect(event.contentType).toBe("text/html");
    expect(event.content.length).toBe(0);
  });

  it("rejects an unknown fetch status", () => {
    expect(() =>
      parseFetchPageResponse({
        status: 9,
        message: "",
        viewerUrl: "",
        finalUrl: "",
        httpStatus: 0,
        title: "",
        html: "",
      }),
    ).toThrow(GrpcResponseError);
  });

  it("forwards fetch requests with the API key", () => {
    const client = new ImauthClient("localhost:1", { apiKey: "k" });
    const FetchPage = jest.fn(() => ({ kind: "stream" }));
    const FetchAttachment = jest.fn(() => ({ kind: "stream" }));
    Object.defineProperty(client, "browserClient", {
      value: { FetchPage, FetchAttachment, close: jest.fn() },
    });

    client.fetchPage(Platform.NAVER, "https://blog.naver.com/x/1");
    client.fetchAttachment(Platform.CINEASTE, "https://cineaste.co.kr/bbs/download.php");

    expect(FetchPage).toHaveBeenCalledWith(
      { platform: Platform.NAVER, url: "https://blog.naver.com/x/1" },
      expect.any(grpc.Metadata),
    );
    const [request, metadata] = FetchAttachment.mock.calls[0] as unknown as [object, grpc.Metadata];
    expect(request).toEqual({
      platform: Platform.CINEASTE,
      url: "https://cineaste.co.kr/bbs/download.php",
      refererUrl: "",
    });
    expect(metadata.get("authorization")).toEqual(["Bearer k"]);
    client.close();
  });
});
