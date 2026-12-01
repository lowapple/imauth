import * as grpc from "@grpc/grpc-js";

type JestMock = ReturnType<typeof jest.fn>;

declare global {
  var imauthTlsMocks: {
    readonly clientClose: JestMock;
    readonly clientConstructor: JestMock;
  };
}

jest.mock("@grpc/grpc-js", () => {
  const actual = jest.requireActual<typeof import("@grpc/grpc-js")>("@grpc/grpc-js");
  const clientClose = jest.fn();
  const clientConstructor = jest.fn(() => ({
    close: clientClose,
    makeServerStreamRequest: jest.fn(),
    makeUnaryRequest: jest.fn(),
  }));
  globalThis.imauthTlsMocks = {
    clientClose,
    clientConstructor,
  };

  return {
    ...actual,
    Client: clientConstructor,
  };
});

import { ImauthClient } from "../src";
import { MAX_RECEIVE_MESSAGE_BYTES } from "../src/grpc_clients";

describe("ImauthClient transport credentials", () => {
  beforeEach(() => {
    jest.clearAllMocks();
  });

  it("uses one insecure credential object for every stub by default", () => {
    // Given: a client without TLS options.
    const insecureCredentials = grpc.credentials.createInsecure();
    const createInsecure = jest
      .spyOn(grpc.credentials, "createInsecure")
      .mockReturnValue(insecureCredentials);

    // When: the client is constructed.
    const client = new ImauthClient("localhost:6100");

    // Then: every stub receives the one insecure credential object.
    expect(createInsecure).toHaveBeenCalledTimes(1);
    expect(globalThis.imauthTlsMocks.clientConstructor).toHaveBeenCalledTimes(4);
    expect(globalThis.imauthTlsMocks.clientConstructor).toHaveBeenNthCalledWith(
      1,
      "localhost:6100",
      insecureCredentials,
      undefined,
    );
    expect(globalThis.imauthTlsMocks.clientConstructor).toHaveBeenNthCalledWith(
      2,
      "localhost:6100",
      insecureCredentials,
      undefined,
    );
    expect(globalThis.imauthTlsMocks.clientConstructor).toHaveBeenNthCalledWith(
      3,
      "localhost:6100",
      insecureCredentials,
      undefined,
    );
    // The browser stub also raises the receive limit for attachments.
    expect(globalThis.imauthTlsMocks.clientConstructor).toHaveBeenNthCalledWith(
      4,
      "localhost:6100",
      insecureCredentials,
      { "grpc.max_receive_message_length": MAX_RECEIVE_MESSAGE_BYTES },
    );

    client.close();
    expect(globalThis.imauthTlsMocks.clientClose).toHaveBeenCalledTimes(4);
  });

  it("uses one TLS credential object and the configured server name for every stub", () => {
    // Given: a PEM root certificate and TLS server name.
    const rootCert = "test root certificate";
    const serverName = "imauth.internal";
    const tlsCredentials = grpc.credentials.createSsl(Buffer.from(rootCert));
    const createSsl = jest.spyOn(grpc.credentials, "createSsl").mockReturnValue(tlsCredentials);
    const channelOptions = {
      "grpc.ssl_target_name_override": serverName,
    };

    // When: the client is constructed with TLS options.
    const client = new ImauthClient("imauth.internal:6100", {
      rootCert,
      serverName,
    });

    // Then: every stub shares the TLS credentials and server-name override.
    expect(createSsl).toHaveBeenCalledWith(Buffer.from(rootCert));
    expect(globalThis.imauthTlsMocks.clientConstructor).toHaveBeenCalledTimes(4);
    const calls = globalThis.imauthTlsMocks.clientConstructor.mock.calls;
    for (const invocation of calls.slice(0, 3)) {
      expect(invocation).toEqual(["imauth.internal:6100", tlsCredentials, channelOptions]);
    }
    expect(calls[3]).toEqual([
      "imauth.internal:6100",
      tlsCredentials,
      { ...channelOptions, "grpc.max_receive_message_length": MAX_RECEIVE_MESSAGE_BYTES },
    ]);

    client.close();
  });

  it("enables TLS without a server-name override", () => {
    // Given: a PEM root certificate without an override name.
    const rootCert = "test root certificate";
    const tlsCredentials = grpc.credentials.createSsl(Buffer.from(rootCert));
    const createSsl = jest.spyOn(grpc.credentials, "createSsl").mockReturnValue(tlsCredentials);

    // When: the client is constructed with only the root certificate.
    const client = new ImauthClient("imauth.internal:6100", { rootCert });

    // Then: TLS is enabled without adding a target-name override.
    expect(createSsl).toHaveBeenCalledWith(Buffer.from(rootCert));
    expect(globalThis.imauthTlsMocks.clientConstructor).toHaveBeenCalledTimes(4);
    const calls = globalThis.imauthTlsMocks.clientConstructor.mock.calls;
    for (const invocation of calls.slice(0, 3)) {
      expect(invocation).toEqual(["imauth.internal:6100", tlsCredentials, undefined]);
    }
    expect(calls[3]).toEqual([
      "imauth.internal:6100",
      tlsCredentials,
      { "grpc.max_receive_message_length": MAX_RECEIVE_MESSAGE_BYTES },
    ]);

    client.close();
  });
});
