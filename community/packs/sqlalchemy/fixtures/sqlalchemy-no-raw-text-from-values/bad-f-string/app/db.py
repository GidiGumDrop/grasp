from sqlalchemy import text


def find_user(conn, email: str):
    return conn.execute(text(f"SELECT * FROM users WHERE email = '{email}'"))
