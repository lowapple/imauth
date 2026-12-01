export enum Platform {
  UNSPECIFIED = 0,
  INSTAGRAM = 1,
  THREADS = 2,
  NAVER = 3,
  NOVELPIA = 4,
  MUNPIA = 5,
  CINEASTE = 6,
}

export enum FetchStatus {
  UNSPECIFIED = 0,
  LOADING = 1,
  /** Automatic clicks did not pass a bot check; pass it at `viewerUrl` and the
   * same fetch continues. */
  CHALLENGE_REQUIRED = 2,
  COMPLETED = 3,
}

/** Progress or result of a browser fetch. Only a `COMPLETED` event carries the
 * result: `html` and `title` for a page, `fileName` and `content` for an
 * attachment. */
export interface FetchEvent {
  readonly status: FetchStatus;
  readonly message: string;
  readonly viewerUrl: string;
  readonly finalUrl: string;
  readonly httpStatus: number;
  readonly contentType: string;
  readonly title: string;
  readonly html: string;
  readonly fileName: string;
  readonly content: Buffer;
}

export enum AuthStatus {
  UNSPECIFIED = 0,
  IDLE = 1,
  LOADING = 2,
  AUTHENTICATING = 3,
  WAITING_FOR_USER = 4,
  CONNECTED = 7,
  FAILED = 8,
}

export interface Cookie {
  readonly name: string;
  readonly value: string;
  readonly domain: string;
  readonly path: string;
  readonly expires: number;
  readonly httpOnly: boolean;
  readonly secure: boolean;
}

export interface AuthEvent {
  readonly status: AuthStatus;
  readonly sessionId: string;
  readonly message: string;
  readonly requiresInput: boolean;
  readonly inputType: string;
  readonly cookies: readonly Cookie[];
  readonly viewerUrl: string;
}

export interface SessionValidation {
  readonly valid: boolean;
  readonly expiresAt: number;
  readonly sessionCookieName: string;
  /** True when the provider itself confirmed `valid`; false when it could not
   * be asked and `valid` only reflects the stored session cookie. */
  readonly verified: boolean;
}

export interface CredentialInfo {
  readonly platform: Platform;
  readonly username: string;
  readonly hasPassword: boolean;
  readonly twofaMethod: string;
}

export interface CredentialSaveResult {
  readonly success: boolean;
  readonly platform: Platform;
  readonly username: string;
}
