// Mirrors crates/protocol/src/rest/{auth,user}.rs and error.rs.

export interface UserDto {
  id: string;
  username: string;
  email: string;
  display_name: string;
  avatar_url: string | null;
  bio: string | null;
  created_at: string;
}

export interface UpdateCurrentUserRequest {
  display_name?: string;
  bio?: string;
}

export interface AuthResponse {
  user: UserDto;
  access_token: string;
  refresh_token: string;
  expires_in: number;
}

export interface RegisterRequest {
  username: string;
  email: string;
  password: string;
  display_name: string;
}

export interface LoginRequest {
  username_or_email: string;
  password: string;
  device_name?: string;
  platform?: string;
}

export interface ApiErrorBody {
  error: {
    code: string;
    message: string;
  };
}
