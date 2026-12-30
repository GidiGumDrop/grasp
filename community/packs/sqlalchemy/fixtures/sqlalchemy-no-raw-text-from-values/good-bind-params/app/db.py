from sqlalchemy import text


def find_user(conn, email: str):
    stmt = text("SELECT * FROM users WHERE email = :email")
    return conn.execute(stmt, {"email": email})
