from sqlalchemy import select

from polar.auth.models import AuthSubject
from polar.authz.repository import select_accessible_org_ids
from polar.models.user_organization import UserOrganization


def f(repository, user):
    return repository.get_organizations_with_role(user)
